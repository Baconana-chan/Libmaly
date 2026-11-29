use crate::data_paths::app_data_root;
use crate::vault;
use reqwest::cookie::CookieStore as _;
use reqwest::header::HeaderValue;
use reqwest::Client;
use reqwest_cookie_store::{CookieStore, CookieStoreMutex};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ── Search Suggestion Cache & Rate Limiter ───────────────────────────────

#[derive(Clone)]
struct CachedResult {
    items: Vec<SearchResultItem>,
    timestamp: u64,
}

struct SearchCache {
    cache: HashMap<String, CachedResult>,
    rate_limits: HashMap<String, u64>, // timestamp of last request per search engine
}

impl SearchCache {
    fn new() -> Self {
        Self {
            cache: HashMap::new(),
            rate_limits: HashMap::new(),
        }
    }

    fn get(&self, key: &str, ttl_secs: u64) -> Option<Vec<SearchResultItem>> {
        let now = now_ms() / 1000;
        self.cache.get(key).and_then(|cached| {
            if now - cached.timestamp < ttl_secs {
                Some(cached.items.clone())
            } else {
                None
            }
        })
    }

    fn set(&mut self, key: String, items: Vec<SearchResultItem>) {
        self.cache.insert(
            key,
            CachedResult {
                items,
                timestamp: now_ms() / 1000,
            },
        );
        // Clean old entries periodically
        let now = now_ms() / 1000;
        self.cache.retain(|_, cached| now - cached.timestamp < 3600); // 1 hour max
    }

    fn check_rate_limit(&mut self, search_engine: &str, min_interval_secs: u64) -> bool {
        let now = now_ms() / 1000;
        let last = self.rate_limits.get(search_engine).copied().unwrap_or(0);
        if now - last < min_interval_secs {
            return false;
        }
        self.rate_limits.insert(search_engine.to_string(), now);
        true
    }
}

static SEARCH_CACHE: LazyLock<Mutex<SearchCache>> =
    LazyLock::new(|| Mutex::new(SearchCache::new()));

// ── Cookie store with disk persistence ────────────────────────────────────

static COOKIE_STORE: Mutex<Option<Arc<CookieStoreMutex>>> = Mutex::new(None);
const F95_COOKIE_VAULT_KEY: &str = "cookies::f95";

fn cookies_path() -> PathBuf {
    app_data_root().join("f95cookies.json")
}

fn load_or_new_store() -> Arc<CookieStoreMutex> {
    if let Ok(Some(raw)) = vault::get_secret(F95_COOKIE_VAULT_KEY) {
        #[allow(deprecated)]
        if let Ok(store) = CookieStore::load_json(Cursor::new(raw.into_bytes())) {
            return Arc::new(CookieStoreMutex::new(store));
        }
    }
    let path = cookies_path();
    if path.exists() {
        if let Ok(bytes) = std::fs::read(&path) {
            #[allow(deprecated)]
            if let Ok(store) = CookieStore::load_json(Cursor::new(bytes.clone())) {
                if let Ok(raw) = String::from_utf8(bytes) {
                    let _ = vault::set_secret(F95_COOKIE_VAULT_KEY, &raw);
                    let _ = std::fs::remove_file(&path);
                }
                return Arc::new(CookieStoreMutex::new(store));
            }
        }
    }
    Arc::new(CookieStoreMutex::new(CookieStore::new(None)))
}

fn save_cookies(store: &CookieStoreMutex) {
    let mut raw = Vec::new();
    {
        let locked = store.lock().unwrap();
        #[allow(deprecated)]
        let _ = locked.save_json(&mut raw);
    }
    if let Ok(serialized) = String::from_utf8(raw) {
        let _ = vault::set_secret(F95_COOKIE_VAULT_KEY, &serialized);
        let _ = std::fs::remove_file(cookies_path());
    }
}

/// F95zone put Cloudflare Turnstile on the sign-in form, so a plain form POST can no longer
/// succeed: the site answers with its "Oops! We ran into some problems" page. The login is done
/// in a real webview window instead and the resulting session cookies are copied into this jar.
pub fn f95_import_webview_cookies(cookies: &[(String, String)]) -> bool {
    let Ok(url) = reqwest::Url::parse("https://f95zone.to/") else {
        return false;
    };
    let store = ensure_store();
    let headers: Vec<HeaderValue> = cookies
        .iter()
        .filter(|(name, value)| {
            !name.is_empty()
                && !value.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                // cf_clearance is bound to the browser's TLS fingerprint, so replaying it from
                // reqwest looks more suspicious than not sending it at all.
                && name != "cf_clearance"
        })
        .filter_map(|(name, value)| {
            HeaderValue::from_str(&format!(
                "{name}={value}; Domain=.f95zone.to; Path=/; Secure"
            ))
            .ok()
        })
        .collect();
    if headers.is_empty() {
        return false;
    }
    store.set_cookies(&mut headers.iter(), &url);

    let logged_in = f95_has_session();
    if logged_in {
        save_cookies(&store);
    }
    logged_in
}

/// True when the jar already carries a XenForo user cookie for f95zone.
pub fn f95_has_session() -> bool {
    let Ok(url) = reqwest::Url::parse("https://f95zone.to/") else {
        return false;
    };
    ensure_store()
        .cookies(&url)
        .and_then(|value| value.to_str().ok().map(|s| s.contains("xf_user=")))
        .unwrap_or(false)
}

fn ensure_store() -> Arc<CookieStoreMutex> {
    let mut guard = COOKIE_STORE.lock().unwrap();
    if guard.is_none() {
        *guard = Some(load_or_new_store());
    }
    guard.as_ref().unwrap().clone()
}

fn make_client(store: Arc<CookieStoreMutex>) -> Client {
    Client::builder()
        .cookie_provider(store)
        .user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
             AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/124.0.0.0 Safari/537.36",
        )
        .build()
        .expect("failed to build reqwest client")
}

pub fn http() -> Client {
    make_client(ensure_store())
}

// ── Media proxy ────────────────────────────────────────────────────────────
// WebView2 refuses F95's attachment CDN with ERR_CERTIFICATE_TRANSPARENCY_REQUIRED
// (the CDN certificate does not satisfy Certificate Transparency), so remote F95
// images are fetched here and served from the app's own origin instead.

pub const MEDIA_PROXY_SCHEME: &str = "libmaly-media";

fn media_url_is_proxyable(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == "f95zone.to" || host.ends_with(".f95zone.to")
}

/// Decode the remote URL carried by a `libmaly-media` request.
pub fn media_target_from_uri(uri: &str) -> Option<String> {
    let parsed = url::Url::parse(uri).ok()?;
    let target = parsed
        .query_pairs()
        .find(|(key, _)| key == "u")
        .map(|(_, value)| value.into_owned())?;
    let target_url = url::Url::parse(&target).ok()?;
    if !matches!(target_url.scheme(), "http" | "https") {
        return None;
    }
    if media_url_is_proxyable(target_url.host_str()?) {
        Some(target)
    } else {
        None
    }
}

fn media_client() -> &'static Client {
    static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .user_agent(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36",
            )
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| Client::new())
    })
}

pub async fn fetch_media_image(uri: &str) -> Result<(Vec<u8>, String), String> {
    let target =
        media_target_from_uri(uri).ok_or_else(|| "unsupported media request".to_string())?;
    let response = media_client()
        .get(&target)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(';').next().unwrap_or(value).trim().to_string())
        .unwrap_or_else(|| "image/jpeg".to_string());
    let bytes = response.bytes().await.map_err(|error| error.to_string())?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("image is too large".to_string());
    }
    Ok((bytes.to_vec(), content_type))
}

// ── Metadata struct ────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct GameMetadata {
    pub source: String, // "f95" | "dlsite" | "vndb" | "mangagamer" | "johren" | "fakku" | "itchio"
    pub source_label: Option<String>,
    pub source_url: String,
    pub title: Option<String>,
    pub version: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Vec<String>,
    pub overview: Option<String>,
    /// For DLsite: HTML fragment (may contain <img>). For F95: plain text paragraphs (\n separated).
    pub overview_html: Option<String>,
    pub cover_url: Option<String>,
    pub screenshots: Vec<String>,
    pub tags: Vec<String>,
    pub relations: Vec<String>,
    pub engine: Option<String>,
    pub os: Option<String>,
    pub language: Option<String>,
    pub censored: Option<String>,
    pub release_date: Option<String>,
    pub last_updated: Option<String>,
    pub rating: Option<String>,
    pub price: Option<String>,
    // extended DLsite fields
    pub circle: Option<String>,
    pub series: Option<String>,
    pub author: Option<String>,
    pub illustration: Option<String>,
    pub voice_actor: Option<String>,
    pub music: Option<String>,
    pub age_rating: Option<String>,
    pub product_format: Option<String>,
    pub file_format: Option<String>,
    pub file_size: Option<String>,
}

fn format_relation_entry(label: &str, title: &str, target: Option<&str>) -> Option<String> {
    let relation_label = label.trim();
    let relation_title = title.trim();
    if relation_label.is_empty() || relation_title.is_empty() {
        return None;
    }

    Some(
        match target.map(str::trim).filter(|value| !value.is_empty()) {
            Some(target) => format!("{}: {} ({})", relation_label, relation_title, target),
            None => format!("{}: {}", relation_label, relation_title),
        },
    )
}

fn push_relation_entry(
    relations: &mut Vec<String>,
    seen: &mut HashSet<String>,
    label: &str,
    title: Option<&str>,
    target: Option<&str>,
) {
    if let Some(entry) = title.and_then(|value| format_relation_entry(label, value, target)) {
        if seen.insert(entry.clone()) {
            relations.push(entry);
        }
    }
}

fn push_relation_entries<I>(
    relations: &mut Vec<String>,
    seen: &mut HashSet<String>,
    label: &str,
    items: I,
) where
    I: IntoIterator<Item = (Option<String>, Option<String>)>,
{
    for (title, target) in items {
        push_relation_entry(relations, seen, label, title.as_deref(), target.as_deref());
    }
}

fn igdb_game_url(slug: Option<&str>, url: Option<&str>) -> Option<String> {
    url.map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            slug.map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .map(|slug| format!("https://www.igdb.com/games/{}", slug))
        })
}

async fn fetch_rawg_relation_page(
    api_key: &str,
    slug: &str,
    endpoint: &str,
    page_size: usize,
) -> Result<Vec<(Option<String>, Option<String>)>, String> {
    #[derive(Deserialize)]
    struct RawgRelationListResponse {
        results: Option<Vec<RawgRelationItem>>,
    }

    #[derive(Deserialize)]
    struct RawgRelationItem {
        name: Option<String>,
        slug: Option<String>,
    }

    let req_url = format!(
        "https://api.rawg.io/api/games/{}/{endpoint}?key={}&page_size={}",
        slug, api_key, page_size
    );

    let resp = http()
        .get(&req_url)
        .send()
        .await
        .map_err(|e| format!("RAWG relation request failed for {}: {}", endpoint, e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "RAWG relation request HTTP {} for {}",
            resp.status(),
            endpoint
        ));
    }

    let parsed: RawgRelationListResponse = resp.json().await.map_err(|e| {
        format!(
            "Failed to parse RAWG relation response for {}: {}",
            endpoint, e
        )
    })?;

    Ok(parsed
        .results
        .unwrap_or_default()
        .into_iter()
        .map(|item| {
            let url = item
                .slug
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| format!("https://rawg.io/games/{}", value));
            (item.name, url)
        })
        .collect())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ScraperFailureKind {
    Parser,
    Network,
    Http,
    Auth,
    NotFound,
    Unsupported,
    Unknown,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ScraperHealthDiagnostic {
    pub source_id: String,
    pub source_label: String,
    pub overall_status: String,
    pub source_wide_parser_failure: bool,
    pub total_attempts: u64,
    pub total_successes: u64,
    pub total_failures: u64,
    pub parser_failure_count: u64,
    pub consecutive_parser_failures: u64,
    pub last_success_at: Option<u64>,
    pub last_failure_at: Option<u64>,
    pub last_failure_kind: Option<String>,
    pub last_failure_reason: Option<String>,
    pub last_failure_url: Option<String>,
    pub recent_failure_reasons: Vec<String>,
}

#[derive(Clone, Debug)]
struct ScraperHealthState {
    source_id: String,
    source_label: String,
    total_attempts: u64,
    total_successes: u64,
    total_failures: u64,
    parser_failure_count: u64,
    consecutive_parser_failures: u64,
    last_success_at: Option<u64>,
    last_failure_at: Option<u64>,
    last_failure_kind: Option<ScraperFailureKind>,
    last_failure_reason: Option<String>,
    last_failure_url: Option<String>,
    recent_failure_reasons: Vec<String>,
}

static SCRAPER_HEALTH: std::sync::OnceLock<Mutex<HashMap<String, ScraperHealthState>>> =
    std::sync::OnceLock::new();
const SOURCE_WIDE_PARSER_FAILURE_THRESHOLD: u64 = 3;
const MAX_RECENT_FAILURE_REASONS: usize = 4;

fn scraper_health_store() -> &'static Mutex<HashMap<String, ScraperHealthState>> {
    SCRAPER_HEALTH.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn classify_scraper_failure(message: &str) -> ScraperFailureKind {
    let lower = message.to_lowercase();
    if lower.contains("unsupported") {
        ScraperFailureKind::Unsupported
    } else if lower.contains("not found") {
        ScraperFailureKind::NotFound
    } else if lower.contains("network error")
        || lower.contains("request failed")
        || lower.contains("connection")
        || lower.contains("timed out")
    {
        ScraperFailureKind::Network
    } else if lower.contains("http ") || lower.starts_with("http") {
        ScraperFailureKind::Http
    } else if lower.contains("login")
        || lower.contains("forbidden")
        || lower.contains("unauthorized")
        || lower.contains("age-gate")
    {
        ScraperFailureKind::Auth
    } else if lower.contains("parse failed")
        || lower.contains("missing")
        || lower.contains("lacked expected")
        || lower.contains("empty or missing")
    {
        ScraperFailureKind::Parser
    } else {
        ScraperFailureKind::Unknown
    }
}

fn remember_failure_reason(reasons: &mut Vec<String>, reason: &str) {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        return;
    }
    reasons.retain(|x| x != trimmed);
    reasons.push(trimmed.to_string());
    if reasons.len() > MAX_RECENT_FAILURE_REASONS {
        let overflow = reasons.len() - MAX_RECENT_FAILURE_REASONS;
        reasons.drain(0..overflow);
    }
}

fn record_scraper_result(
    source_id: &str,
    source_label: &str,
    url: &str,
    result: &Result<GameMetadata, String>,
) {
    let mut store = scraper_health_store().lock().unwrap();
    let entry = store
        .entry(source_id.to_string())
        .or_insert_with(|| ScraperHealthState {
            source_id: source_id.to_string(),
            source_label: source_label.to_string(),
            total_attempts: 0,
            total_successes: 0,
            total_failures: 0,
            parser_failure_count: 0,
            consecutive_parser_failures: 0,
            last_success_at: None,
            last_failure_at: None,
            last_failure_kind: None,
            last_failure_reason: None,
            last_failure_url: None,
            recent_failure_reasons: Vec::new(),
        });

    entry.total_attempts += 1;
    match result {
        Ok(_) => {
            entry.total_successes += 1;
            entry.consecutive_parser_failures = 0;
            entry.last_success_at = Some(now_ms());
        }
        Err(reason) => {
            let kind = classify_scraper_failure(reason);
            entry.total_failures += 1;
            entry.last_failure_at = Some(now_ms());
            entry.last_failure_kind = Some(kind.clone());
            entry.last_failure_reason = Some(reason.clone());
            entry.last_failure_url = Some(url.to_string());
            remember_failure_reason(&mut entry.recent_failure_reasons, reason);
            if kind == ScraperFailureKind::Parser {
                entry.parser_failure_count += 1;
                entry.consecutive_parser_failures += 1;
            } else {
                entry.consecutive_parser_failures = 0;
            }
        }
    }
}

fn health_status(entry: &ScraperHealthState) -> String {
    if entry.consecutive_parser_failures >= SOURCE_WIDE_PARSER_FAILURE_THRESHOLD {
        "parser_failed".to_string()
    } else if entry.parser_failure_count > 0 {
        "degraded".to_string()
    } else {
        "healthy".to_string()
    }
}

fn has_text(value: Option<&String>) -> bool {
    value.map(|x| !x.trim().is_empty()).unwrap_or(false)
}

fn validate_metadata_shape(
    source_id: &str,
    source_label: &str,
    meta: &GameMetadata,
) -> Result<(), String> {
    if !has_text(meta.title.as_ref()) {
        return Err(match source_id {
            "f95" => "Missing F95 thread title selector".to_string(),
            "dlsite" => "Missing DLsite product title selector".to_string(),
            "vndb" => "VNDB response missing title".to_string(),
            _ => format!("Missing {source_label} product title"),
        });
    }

    let has_primary_fields = has_text(meta.cover_url.as_ref())
        || has_text(meta.overview.as_ref())
        || has_text(meta.overview_html.as_ref())
        || has_text(meta.developer.as_ref())
        || has_text(meta.price.as_ref())
        || has_text(meta.version.as_ref())
        || has_text(meta.rating.as_ref())
        || !meta.tags.is_empty()
        || !meta.screenshots.is_empty()
        || !meta.relations.is_empty();

    if !has_primary_fields {
        return Err(match source_id {
            "f95" => "F95 parser returned empty or missing expected thread fields".to_string(),
            "dlsite" => "DLsite parser lacked expected product fields".to_string(),
            "vndb" => "VNDB response lacked expected metadata fields".to_string(),
            _ => format!("{source_label} parser lacked expected product fields"),
        });
    }

    Ok(())
}

pub(crate) fn finalize_scrape_result(
    source_id: &str,
    source_label: &str,
    url: &str,
    result: Result<GameMetadata, String>,
) -> Result<GameMetadata, String> {
    let validated = match result {
        Ok(meta) => match validate_metadata_shape(source_id, source_label, &meta) {
            Ok(()) => Ok(meta),
            Err(reason) => Err(reason),
        },
        Err(err) => Err(err),
    };
    record_scraper_result(source_id, source_label, url, &validated);
    validated
}

#[tauri::command]
pub fn get_scraper_health_snapshot() -> Vec<ScraperHealthDiagnostic> {
    let store = scraper_health_store().lock().unwrap();
    let mut out = store
        .values()
        .cloned()
        .map(|entry| {
            let overall_status = health_status(&entry);
            ScraperHealthDiagnostic {
                source_id: entry.source_id,
                source_label: entry.source_label,
                source_wide_parser_failure: overall_status == "parser_failed",
                overall_status,
                total_attempts: entry.total_attempts,
                total_successes: entry.total_successes,
                total_failures: entry.total_failures,
                parser_failure_count: entry.parser_failure_count,
                consecutive_parser_failures: entry.consecutive_parser_failures,
                last_success_at: entry.last_success_at,
                last_failure_at: entry.last_failure_at,
                last_failure_kind: entry.last_failure_kind.map(|x| match x {
                    ScraperFailureKind::Parser => "parser".to_string(),
                    ScraperFailureKind::Network => "network".to_string(),
                    ScraperFailureKind::Http => "http".to_string(),
                    ScraperFailureKind::Auth => "auth".to_string(),
                    ScraperFailureKind::NotFound => "not_found".to_string(),
                    ScraperFailureKind::Unsupported => "unsupported".to_string(),
                    ScraperFailureKind::Unknown => "unknown".to_string(),
                }),
                last_failure_reason: entry.last_failure_reason,
                last_failure_url: entry.last_failure_url,
                recent_failure_reasons: entry.recent_failure_reasons,
            }
        })
        .collect::<Vec<_>>();
    out.sort_by(|a, b| a.source_label.cmp(&b.source_label));
    out
}

// ── F95zone ────────────────────────────────────────────────────────────────

const F95_BROWSER_LOGIN_HINT: &str = "F95zone now requires a Cloudflare browser check on every sign-in. \
     Use «Open sign-in window»: the session is imported automatically.";

/// Returns `(csrf_token, already_logged_in, needs_browser_check)`.
async fn f95_get_login_state() -> Result<(String, bool, bool), String> {
    let resp = http()
        .get("https://f95zone.to/login/")
        .send()
        .await
        .map_err(|e| e.to_string())?;

    let body = resp.text().await.map_err(|e| e.to_string())?;
    let doc = Html::parse_document(&body);

    // If already logged in the page redirects / has no login form
    let already = !body.contains("name=\"login\"");
    // Cloudflare Turnstile is injected as `js-xfts` + a `cf-turnstile-response` field; without a
    // solved challenge the POST is rejected before the credentials are even looked at.
    let needs_browser = body.contains("cf-turnstile") || body.contains("js-xfts");

    let token = {
        let sel = Selector::parse("input[name=_xfToken]").unwrap();
        doc.select(&sel)
            .next()
            .and_then(|el| el.value().attr("value"))
            .unwrap_or("")
            .to_string()
    };

    Ok((token, already, needs_browser))
}

#[tauri::command]
pub async fn f95_login(username: String, password: String) -> Result<bool, String> {
    let (token, already, needs_browser) = f95_get_login_state().await?;
    if already {
        return Ok(true);
    }
    if needs_browser {
        return Err(F95_BROWSER_LOGIN_HINT.to_string());
    }

    let params = [
        ("login", username.as_str()),
        ("password", password.as_str()),
        ("remember", "1"),
        ("_xfRedirect", "/"),
        ("_xfToken", token.as_str()),
    ];

    let resp = http()
        .post("https://f95zone.to/login/login")
        .form(&params)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    // XenForo redirects to "/" on success
    let success = resp.status().is_success() || resp.status().as_u16() == 303;

    // Double-check by fetching a page that's only accessible when logged in
    if success {
        let check = http()
            .get("https://f95zone.to/")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let body = check.text().await.map_err(|e| e.to_string())?;
        let logged_in = !body.contains("data-logged-in=\"false\"");
        if logged_in {
            // Persist cookies so next app launch stays logged in
            save_cookies(&ensure_store());
        }
        return Ok(logged_in);
    }

    Ok(false)
}

#[tauri::command]
pub async fn f95_logout() -> Result<(), String> {
    // Replace the store with a fresh empty one and delete the cookie file
    *COOKIE_STORE.lock().unwrap() = Some(Arc::new(CookieStoreMutex::new(CookieStore::new(None))));
    vault::delete_secret(F95_COOKIE_VAULT_KEY)?;
    let _ = std::fs::remove_file(cookies_path());
    Ok(())
}

#[tauri::command]
pub async fn f95_is_logged_in() -> Result<bool, String> {
    if f95_has_session() {
        return Ok(true);
    }
    let resp = http()
        .get("https://f95zone.to/")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let body = resp.text().await.map_err(|e| e.to_string())?;
    Ok(body.contains("data-logged-in=\"true\""))
}

// ── DLsite auth ──────────────────────────────────────────────────────────────
// DLsite uses a separate viviON ID SPA at login.dlsite.com.
// The login flow:
//   1. GET  login.dlsite.com/login  → sets XSRF-TOKEN cookie
//   2. POST login.dlsite.com/api/login  JSON {login_id, password},
//          header X-XSRF-TOKEN: <token>
//   3. Verify via  www.dlsite.com/home/mypage  (redirects to /home/  if not logged in)

static DLSITE_STORE: Mutex<Option<Arc<CookieStoreMutex>>> = Mutex::new(None);
static SUGGEST_CACHE: std::sync::OnceLock<Mutex<HashMap<String, Vec<SearchResultItem>>>> =
    std::sync::OnceLock::new();
const DLSITE_COOKIE_VAULT_KEY: &str = "cookies::dlsite";

fn suggest_cache() -> &'static Mutex<HashMap<String, Vec<SearchResultItem>>> {
    SUGGEST_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn dlsite_cookies_path() -> PathBuf {
    app_data_root().join("dlsite_cookies.json")
}

fn dlsite_load_or_new_store() -> Arc<CookieStoreMutex> {
    if let Ok(Some(raw)) = vault::get_secret(DLSITE_COOKIE_VAULT_KEY) {
        #[allow(deprecated)]
        if let Ok(store) = CookieStore::load_json(Cursor::new(raw.into_bytes())) {
            return Arc::new(CookieStoreMutex::new(store));
        }
    }
    let path = dlsite_cookies_path();
    if path.exists() {
        if let Ok(bytes) = std::fs::read(&path) {
            #[allow(deprecated)]
            if let Ok(store) = CookieStore::load_json(Cursor::new(bytes.clone())) {
                if let Ok(raw) = String::from_utf8(bytes) {
                    let _ = vault::set_secret(DLSITE_COOKIE_VAULT_KEY, &raw);
                    let _ = std::fs::remove_file(&path);
                }
                return Arc::new(CookieStoreMutex::new(store));
            }
        }
    }
    Arc::new(CookieStoreMutex::new(CookieStore::new(None)))
}

fn dlsite_save_cookies(store: &CookieStoreMutex) {
    let mut raw = Vec::new();
    {
        let locked = store.lock().unwrap();
        #[allow(deprecated)]
        let _ = locked.save_json(&mut raw);
    }
    if let Ok(serialized) = String::from_utf8(raw) {
        let _ = vault::set_secret(DLSITE_COOKIE_VAULT_KEY, &serialized);
        let _ = std::fs::remove_file(dlsite_cookies_path());
    }
}

fn dlsite_ensure_store() -> Arc<CookieStoreMutex> {
    let mut guard = DLSITE_STORE.lock().unwrap();
    if guard.is_none() {
        *guard = Some(dlsite_load_or_new_store());
    }
    guard.as_ref().unwrap().clone()
}

pub fn dlsite_http() -> Client {
    make_client(dlsite_ensure_store())
}

#[tauri::command]
pub async fn dlsite_login(login_id: String, password: String) -> Result<bool, String> {
    // Step 1: GET login page to obtain the _token hidden field and initial cookies
    let page_resp = dlsite_http()
        .get("https://login.dlsite.com/login")
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header("Accept-Language", "en-US,en;q=0.9,ja;q=0.8")
        .send()
        .await
        .map_err(|e| format!("Failed to reach DLsite login page: {}", e))?;

    let body = page_resp.text().await.map_err(|e| e.to_string())?;

    // Extract CSRF _token from the HTML form
    let token = {
        let doc = Html::parse_document(&body);
        let sel = Selector::parse("input[name=_token]").unwrap();
        doc.select(&sel)
            .next()
            .and_then(|el| el.value().attr("value"))
            .unwrap_or("")
            .to_string()
    };

    if token.is_empty() {
        return Err("Failed to extract CSRF token from DLsite login page.".into());
    }

    // Step 2: POST form-encoded credentials
    let params = [
        ("_token", token.as_str()),
        ("login_id", login_id.as_str()),
        ("password", password.as_str()),
    ];

    let resp = dlsite_http()
        .post("https://login.dlsite.com/login")
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header("Referer", "https://login.dlsite.com/login")
        .header("Origin", "https://login.dlsite.com")
        .form(&params)
        .send()
        .await
        .map_err(|e| format!("Login request failed: {}", e))?;

    // On success, DLsite typically redirects to a dashboard or mypage (302)
    // Reqwest follows redirects by default, so we check if the final response is successful.
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("Login failed (HTTP {})", status));
    }

    // Step 3: Verify by hitting mypage
    let check = dlsite_http()
        .get("https://www.dlsite.com/home/mypage/")
        .header("Accept-Language", "en-US,en;q=0.9,ja;q=0.8")
        .send()
        .await
        .map_err(|e| e.to_string())?;

    // If redirected away from /home/mypage, not truly logged in
    let final_url = check.url().to_string();
    let logged_in = final_url.contains("/home/mypage") || final_url.contains("/maniax/mypage");

    if logged_in {
        dlsite_save_cookies(&dlsite_ensure_store());
    }

    Ok(logged_in)
}

#[tauri::command]
pub async fn dlsite_logout() -> Result<(), String> {
    *DLSITE_STORE.lock().unwrap() = Some(Arc::new(CookieStoreMutex::new(CookieStore::new(None))));
    vault::delete_secret(DLSITE_COOKIE_VAULT_KEY)?;
    let _ = std::fs::remove_file(dlsite_cookies_path());
    Ok(())
}

#[tauri::command]
pub async fn dlsite_is_logged_in() -> Result<bool, String> {
    let resp = dlsite_http()
        .get("https://www.dlsite.com/home/mypage/")
        .header("Accept-Language", "en-US,en;q=0.9,ja;q=0.8")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let final_url = resp.url().to_string();
    Ok(final_url.contains("/home/mypage") || final_url.contains("/maniax/mypage"))
}

// ── FAKKU auth ───────────────────────────────────────────────────────────────
static FAKKU_STORE: Mutex<Option<Arc<CookieStoreMutex>>> = Mutex::new(None);
const FAKKU_COOKIE_VAULT_KEY: &str = "cookies::fakku";

fn fakku_cookies_path() -> PathBuf {
    app_data_root().join("fakku_cookies.json")
}

fn fakku_load_or_new_store() -> Arc<CookieStoreMutex> {
    if let Ok(Some(raw)) = vault::get_secret(FAKKU_COOKIE_VAULT_KEY) {
        #[allow(deprecated)]
        if let Ok(store) = CookieStore::load_json(Cursor::new(raw.into_bytes())) {
            return Arc::new(CookieStoreMutex::new(store));
        }
    }
    let path = fakku_cookies_path();
    if path.exists() {
        if let Ok(bytes) = std::fs::read(&path) {
            #[allow(deprecated)]
            if let Ok(store) = CookieStore::load_json(Cursor::new(bytes.clone())) {
                if let Ok(raw) = String::from_utf8(bytes) {
                    let _ = vault::set_secret(FAKKU_COOKIE_VAULT_KEY, &raw);
                    let _ = std::fs::remove_file(&path);
                }
                return Arc::new(CookieStoreMutex::new(store));
            }
        }
    }
    Arc::new(CookieStoreMutex::new(CookieStore::new(None)))
}

fn fakku_save_cookies(store: &CookieStoreMutex) {
    let mut raw = Vec::new();
    {
        let locked = store.lock().unwrap();
        #[allow(deprecated)]
        let _ = locked.save_json(&mut raw);
    }
    if let Ok(serialized) = String::from_utf8(raw) {
        let _ = vault::set_secret(FAKKU_COOKIE_VAULT_KEY, &serialized);
        let _ = std::fs::remove_file(fakku_cookies_path());
    }
}

fn fakku_ensure_store() -> Arc<CookieStoreMutex> {
    let mut guard = FAKKU_STORE.lock().unwrap();
    if guard.is_none() {
        *guard = Some(fakku_load_or_new_store());
    }
    guard.as_ref().unwrap().clone()
}

fn fakku_http() -> Client {
    make_client(fakku_ensure_store())
}

fn extract_fakku_csrf_token(doc: &Html) -> Option<String> {
    // Try common hidden-input csrf patterns first.
    for selector in [
        "input[name=_token]",
        "input[name=csrf_token]",
        "input[name=csrf]",
        "input[name=authenticity_token]",
    ] {
        if let Some(token) = doc
            .select(&sel(selector))
            .next()
            .and_then(|el| el.value().attr("value"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            return Some(token);
        }
    }
    // Fallback to meta csrf token.
    doc.select(&sel("meta[name='csrf-token']"))
        .next()
        .and_then(|el| el.value().attr("content"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn fakku_login_looks_successful(body: &str) -> bool {
    let lower = body.to_lowercase();
    let has_logout = lower.contains("/logout")
        || lower.contains("sign out")
        || lower.contains("log out")
        || lower.contains("my account");
    let has_login =
        lower.contains("/login") || lower.contains("sign in") || lower.contains("log in");
    has_logout && !has_login
}

#[tauri::command]
pub async fn fakku_login(email: String, password: String) -> Result<bool, String> {
    // 1) Load login page and CSRF.
    let page = fakku_http()
        .get("https://www.fakku.net/login")
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
        .map_err(|e| format!("Failed to reach FAKKU login page: {}", e))?;
    if !page.status().is_success() {
        return Err(format!("FAKKU login page HTTP {}", page.status()));
    }
    let body = page.text().await.map_err(|e| e.to_string())?;
    let csrf = {
        let doc = Html::parse_document(&body);
        extract_fakku_csrf_token(&doc)
    };

    // 2) Submit credentials. FAKKU login is JS-driven, so try several likely endpoints/payloads.
    let mut success = false;
    let csrf_header = csrf.clone().unwrap_or_default();

    // 2a) Classic form post.
    {
        let mut params: Vec<(&str, &str)> = vec![
            ("email", email.as_str()),
            ("password", password.as_str()),
            ("remember", "1"),
        ];
        if let Some(token) = csrf.as_deref() {
            params.push(("_token", token));
            params.push(("csrf_token", token));
            params.push(("csrf", token));
            params.push(("authenticity_token", token));
        }
        let resp = fakku_http()
            .post("https://www.fakku.net/login")
            .header("Referer", "https://www.fakku.net/login")
            .header("Origin", "https://www.fakku.net")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("x-csrf-token", csrf_header.clone())
            .form(&params)
            .send()
            .await
            .map_err(|e| format!("FAKKU login request failed: {}", e))?;
        if resp.status().is_success() || resp.status().is_redirection() {
            success = true;
        }
    }

    // 2b) JSON endpoint fallbacks used by modern web apps.
    if !success {
        let candidates = [
            "https://www.fakku.net/api/auth/login",
            "https://www.fakku.net/api/login",
            "https://www.fakku.net/api/auth/sign-in",
            "https://www.fakku.net/api/auth/signin",
        ];
        for endpoint in candidates {
            let payload = serde_json::json!({
                "email": email,
                "password": password,
            });
            let resp = match fakku_http()
                .post(endpoint)
                .header("Referer", "https://www.fakku.net/login")
                .header("Origin", "https://www.fakku.net")
                .header("Accept", "application/json, text/plain, */*")
                .header("Content-Type", "application/json")
                .header("x-csrf-token", csrf_header.clone())
                .json(&payload)
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => continue,
            };
            if resp.status().is_success() || resp.status().is_redirection() {
                success = true;
                break;
            }
        }
    }

    if !success {
        return Err("FAKKU login request was rejected.".to_string());
    }

    // 3) Verify by reloading homepage with authenticated cookies.
    let check = fakku_http()
        .get("https://www.fakku.net/")
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let check_body = check.text().await.map_err(|e| e.to_string())?;
    let logged_in = fakku_login_looks_successful(&check_body);
    if logged_in {
        fakku_save_cookies(&fakku_ensure_store());
    }
    Ok(logged_in)
}

#[tauri::command]
pub async fn fakku_logout() -> Result<(), String> {
    *FAKKU_STORE.lock().unwrap() = Some(Arc::new(CookieStoreMutex::new(CookieStore::new(None))));
    vault::delete_secret(FAKKU_COOKIE_VAULT_KEY)?;
    let _ = std::fs::remove_file(fakku_cookies_path());
    Ok(())
}

#[tauri::command]
pub async fn fakku_is_logged_in() -> Result<bool, String> {
    let resp = fakku_http()
        .get("https://www.fakku.net/")
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let body = resp.text().await.map_err(|e| e.to_string())?;
    Ok(fakku_login_looks_successful(&body))
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).unwrap_or_else(|_| Selector::parse("__never__").unwrap())
}

fn normalize_f95_thread_url(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if let Some(hash_idx) = s.find('#') {
        s.truncate(hash_idx);
    }
    if let Some(q_idx) = s.find('?') {
        s.truncate(q_idx);
    }
    if let Some(idx) = s.find("/threads/") {
        let prefix = &s[..idx + "/threads/".len()];
        let rest = &s[idx + "/threads/".len()..];
        // Keep only first path segment after /threads/, strip page/post tails.
        let first = rest.split('/').next().unwrap_or(rest).trim_matches('/');
        if !first.is_empty() {
            return format!("{prefix}{first}/");
        }
    }
    s
}

fn text_of(doc: &Html, selector: &str) -> Option<String> {
    let s = sel(selector);
    doc.select(&s)
        .next()
        .map(|el| el.text().collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty())
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Extract `<b>Label</b>: value` blocks from the first post on F95zone.
/// The value runs to the next line break; guest-only "log in to see links" walls are dropped.
fn extract_field(html_text: &str, label: &str) -> Option<String> {
    let needle = format!("<b>{}</b>:", label);
    let idx = html_text.find(&needle)?;
    let after = &html_text[idx + needle.len()..];
    // Fields are separated by <br> in F95 opening posts. Never cut at <b>: the value
    // itself may be bold (e.g. `<b>Developer</b>: <b>OKKSG</b>`).
    let end = after.find("<br").unwrap_or_else(|| after.len().min(400));
    let mut raw = &after[..end];
    // Drop the guest placeholder so its sentence never becomes the value.
    if let Some(pos) = raw.find("messageHide") {
        let cut = raw[..pos].rfind('<').unwrap_or(0);
        raw = &raw[..cut];
    }
    let doc = Html::parse_fragment(raw);
    let cleaned = collapse_ws(&doc.root_element().text().collect::<String>());
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// F95 opening posts append store/social buttons (DLsite, Ci-en, Patreon, …) right
/// after the developer name; the name itself is everything before the first button.
fn clean_developer(value: &str) -> String {
    const STORE_LINKS: [&str; 20] = [
        "dlsite",
        "ci-en",
        "patreon",
        "itch.io",
        "discord",
        "twitter",
        "pixiv",
        "fanbox",
        "subscribestar",
        "boosty",
        "kickstarter",
        "steam",
        "website",
        "blogspot",
        "buy me a coffee",
        "bluesky",
        "gumroad",
        "linktree",
        "f95zone",
        "f95",
    ];
    let lower = value.to_ascii_lowercase();
    let mut cut = value.len();
    for word in STORE_LINKS {
        if let Some(pos) = lower.find(word) {
            cut = cut.min(pos);
        }
    }
    let mut out = value[..cut].to_string();
    // Trailing separators left behind by the cut ("OKKSG - ", "OKKSG / ").
    while let Some(c) = out.chars().last() {
        if c == '-' || c == '|' || c == ',' || c == '/' || c == '–' || c == '—' || c.is_whitespace() {
            out.pop();
        } else {
            break;
        }
    }
    out.trim().to_string()
}

/// F95 renders engine/status prefixes as child badges (`<span class="p-title-prefix">`,
/// labels, links) inside `h1.p-title-value`; only the direct text nodes are the title.
fn f95_title(doc: &Html) -> Option<String> {
    use scraper::node::Node;
    let el = doc.select(&sel("h1.p-title-value")).next()?;
    let mut text = String::new();
    for node in el.children() {
        if let Node::Text(t) = node.value() {
            text.push_str(t);
        }
    }
    let text = collapse_ws(&text);
    if text.is_empty() {
        return None;
    }
    // Strip the `[v1.0.4] [OKKSG]` tail.
    let bracket = text.find('[').unwrap_or(text.len());
    let title = text[..bracket].trim().to_string();
    if title.is_empty() {
        None
    } else {
        Some(title)
    }
}

fn f95_is_junk_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "tags list" | "tag list" | "tags" | "genre" | "spoiler" | "click to reveal or hide spoiler"
    )
}

/// Thread tags come from the tag list of the thread; wide `a[href*='tags']` matches
/// pick up UI links such as "Tags List", so only `a.tagItem` inside a tag list counts.
fn f95_tags(doc: &Html, post_html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let tag_sel = sel(".js-tagList a.tagItem, .tagList a.tagItem, .js-tagList .tagItem");
    for el in doc.select(&tag_sel) {
        let tag = collapse_ws(&el.text().collect::<String>());
        if tag.is_empty() || f95_is_junk_tag(&tag) {
            continue;
        }
        if seen.insert(tag.to_ascii_lowercase()) {
            out.push(tag);
        }
    }
    if !out.is_empty() {
        return out;
    }
    // Fallback: the Genre spoiler of the opening post.
    if let Some(idx) = post_html.find("<b>Genre</b>") {
        let after = &post_html[idx + "<b>Genre</b>".len()..];
        let end = after.find("</div>").unwrap_or(after.len().min(2000));
        let frag = Html::parse_fragment(&after[..end]);
        let text = frag.root_element().text().collect::<String>();
        for part in text.split(|c| c == ',' || c == '\n') {
            let tag = collapse_ws(part.trim_start_matches(|c: char| c == ':' || c.is_whitespace()));
            if tag.is_empty() || f95_is_junk_tag(&tag) {
                continue;
            }
            if seen.insert(tag.to_ascii_lowercase()) {
                out.push(tag);
            }
        }
    }
    out
}

/// F95 stores image sources protocol-relative (`//attachments.f95zone.to/...`) or
/// root-relative (`/attachments/...`), which the webview resolves against the app
/// origin and fails to load. Make them absolute and drop placeholders/icons.
fn absolutize_media_url(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty() || value.starts_with("data:") || value.starts_with("blob:") {
        return None;
    }
    let url = if let Some(rest) = value.strip_prefix("//") {
        format!("https://{}", rest)
    } else if value.starts_with('/') {
        format!("https://f95zone.to{}", value)
    } else if value.starts_with("http://") || value.starts_with("https://") {
        value.to_string()
    } else {
        return None;
    };
    let lower = url.to_ascii_lowercase();
    for junk in [
        "smilie",
        "/styles/",
        "/data/avatars",
        "/data/assets",
        "no_image",
        "spacer.",
    ] {
        if lower.contains(junk) {
            return None;
        }
    }
    Some(url)
}

fn is_direct_image_url(url: &str) -> bool {
    let lower = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn f95_img_src(img: &scraper::ElementRef) -> Option<String> {
    let class = img.value().attr("class").unwrap_or("").to_ascii_lowercase();
    if class.contains("smilie") {
        return None;
    }
    // data-src/data-lazy-src hold the real file; src is often a placeholder gif.
    for attr in ["data-src", "data-lazy-src", "src"] {
        if let Some(value) = img.value().attr(attr) {
            if let Some(url) = absolutize_media_url(value) {
                return Some(url);
            }
        }
    }
    None
}

/// Cover is the first image of the opening post, screenshots are the rest.
/// `a.js-lbImage` may point at an attachment page, so its href is used only when it
/// is the image file itself; otherwise the `<img>` inside the link is used.
fn f95_media(doc: &Html) -> (Option<String>, Vec<String>) {
    let mut urls: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Document order: the first image of the opening post is the cover, the rest are screenshots.
    for img in doc.select(&sel(".message-body .bbWrapper img")) {
        if let Some(url) = f95_full_img_url(&img) {
            if seen.insert(url.clone()) {
                urls.push(url);
            }
        }
    }
    let cover = urls.first().cloned();
    let screenshots = urls.into_iter().skip(1).take(8).collect();
    (cover, screenshots)
}

/// Resolve an `<img>` of the opening post to the best available file.
/// A lightbox link around the thumbnail points at the full-size image; the lazy
/// thumbnail path (`/thumb/foo.jpg`) is upgraded when no link is present.
fn f95_full_img_url(img: &scraper::ElementRef) -> Option<String> {
    let own = f95_img_src(img);
    let mut node = img.parent();
    while let Some(current) = node {
        if let Some(el) = scraper::ElementRef::wrap(current) {
            let tag = el.value().name();
            let class = el.value().attr("class").unwrap_or("");
            if class.split_whitespace().any(|c| c == "js-lbImage") {
                if let Some(full) = el
                    .value()
                    .attr("href")
                    .and_then(absolutize_media_url)
                    .filter(|url| is_direct_image_url(url))
                {
                    return Some(full);
                }
                break;
            }
            if tag == "div" || tag == "article" || tag == "body" {
                break;
            }
        }
        node = current.parent();
    }
    own.map(|url| url.replace("/thumb/", "/"))
}

#[tauri::command]
pub async fn fetch_f95_metadata(url: String) -> Result<GameMetadata, String> {
    let normalized_url = normalize_f95_thread_url(&url);
    let result = async {
        let resp = http()
            .get(&normalized_url)
            .send()
            .await
            .map_err(|e| format!("Network error: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }

        let body = resp.text().await.map_err(|e| e.to_string())?;
        let doc = Html::parse_document(&body);

        // ── Title ────────────────────────────────────────────────────────
        // Engine/status prefixes are child badges inside the h1; only text nodes are the title.
        let title = f95_title(&doc).unwrap_or_default();

        // ── First post HTML ───────────────────────────────────────────────
        let post_sel = sel(".message-body .bbWrapper");
        let post_html = doc
            .select(&post_sel)
            .next()
            .map(|el| el.inner_html())
            .unwrap_or_default();

        // ── Cover + screenshots ──────────────────────────────────────────
        // Absolute URLs of real image files (cover first, then up to 8 screenshots).
        let (cover_url, screenshots) = f95_media(&doc);

        // ── Overview text ────────────────────────────────────────────────
        // Extract HTML between Overview header and the next <b>Field</b>: block
        let (overview, overview_html_f95) = {
            let idx = post_html
                .find("<b>Overview</b>")
                .or_else(|| post_html.find("<b>Overview:</b>"));
            if let Some(i) = idx {
                let after = &post_html[i..];
                // cut off at the next <b>Something</b>: pattern
                let end = {
                    let search = &after[15..]; // skip past the <b>Overview</b> itself
                    search
                        .find("<b>")
                        .map(|e| e + 15)
                        .unwrap_or(after.len().min(4000))
                };
                let fragment_html = after[..end].to_string();
                let d = Html::parse_fragment(&fragment_html);
                let plain: String = d
                    .root_element()
                    .text()
                    .collect::<String>()
                    .lines()
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty() && *l != "Overview" && *l != "Overview:")
                    .collect::<Vec<_>>()
                    .join("\n\n"); // preserve paragraphs
                let overview = if plain.is_empty() { None } else { Some(plain) };
                (overview, None::<String>)
            } else {
                (None, None)
            }
        };

        // ── Metadata fields via <b>Label</b>: pattern ────────────────────
        let version = extract_field(&post_html, "Version");
        let developer = extract_field(&post_html, "Developer")
            .map(|value| clean_developer(&value))
            .filter(|value| !value.is_empty());
        let censored = extract_field(&post_html, "Censored");
        let os = extract_field(&post_html, "OS");
        let language = extract_field(&post_html, "Language");
        let engine = extract_field(&post_html, "Engine");
        let release_date = extract_field(&post_html, "Release Date");
        let last_updated = extract_field(&post_html, "Thread Updated");

        // ── Tags / Genre ─────────────────────────────────────────────────
        let tags = f95_tags(&doc, &post_html);

        // ── Rating ───────────────────────────────────────────────────────
        let rating = text_of(&doc, ".bratr-vote-content").map(|s| s.trim().to_string());

        Ok(GameMetadata {
            source: "f95".into(),
            source_label: Some("F95zone".into()),
            source_url: normalized_url.clone(),
            title: if title.is_empty() { None } else { Some(title) },
            version,
            developer,
            publisher: None,
            genres: Vec::new(),
            overview,
            overview_html: overview_html_f95,
            cover_url,
            screenshots,
            tags,
            relations: vec![],
            engine,
            os,
            language,
            censored,
            release_date,
            last_updated,
            rating,
            price: None,
            circle: None,
            series: None,
            author: None,
            illustration: None,
            voice_actor: None,
            music: None,
            age_rating: None,
            product_format: None,
            file_format: None,
            file_size: None,
        })
    }
    .await;
    finalize_scrape_result("f95", "F95zone", &normalized_url, result)
}

// ── DLsite ─────────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn fetch_dlsite_metadata(url: String) -> Result<GameMetadata, String> {
    let result = async {
        let resp = dlsite_http()
            .get(&url)
            .header("Accept-Language", "en-US,en;q=0.9,ja;q=0.8")
            .send()
            .await
            .map_err(|e| format!("Network error: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }

        let body = resp.text().await.map_err(|e| e.to_string())?;
        let doc = Html::parse_document(&body);

        // ── Title ────────────────────────────────────────────────────────
        let title = text_of(&doc, "#work_name")
            .or_else(|| text_of(&doc, "h1.title"))
            .or_else(|| text_of(&doc, ".work_name"));

        // ── Cover ────────────────────────────────────────────────────────
        let cover_url = {
            let sel_list = [
                "#work_img_main img",
                ".work_thumb img",
                ".slider_item img",
                "#mainVisual img",
            ];
            sel_list.iter().find_map(|s| {
                let sel = sel(s);
                doc.select(&sel).next().and_then(|el| {
                    el.value()
                        .attr("src")
                        .or_else(|| el.value().attr("data-src"))
                        .map(|u| {
                            if u.starts_with("//") {
                                format!("https:{}", u)
                            } else {
                                u.to_string()
                            }
                        })
                })
            })
        };

        // ── Screenshots ──────────────────────────────────────────────────
        // DLsite stores slider images in several selectors; also try the parts area thumbnails
        let screenshots: Vec<String> = {
            let selectors = [
                ".product-slider-data div[data-src]",
                ".work_parts_slider li img",
                ".slider_item img",
                "#work_slider li img",
                ".work_secondary_slider_img img",
            ];
            let mut urls: Vec<String> = Vec::new();
            for s in &selectors {
                let img_sel = sel(s);
                for el in doc.select(&img_sel) {
                    let src = el
                        .value()
                        .attr("data-src")
                        .or_else(|| el.value().attr("src"))
                        .or_else(|| el.value().attr("data-lazy-src"))
                        .unwrap_or("");
                    if src.is_empty() {
                        continue;
                    }
                    let full = if src.starts_with("//") {
                        format!("https:{}", src)
                    } else {
                        src.to_string()
                    };
                    // skip tiny icons and main cover (already in cover_url)
                    if full.contains("dlsite")
                        && !full.contains("_img_sam")
                        && !full.contains("no_image")
                    {
                        urls.push(full);
                    }
                }
                if !urls.is_empty() {
                    break;
                }
            }
            // Fallback: look in raw HTML for img.dlsite.jp URLs in a slider context
            if urls.is_empty() {
                let slider_re: Vec<_> = body
                    .split('"')
                    .filter(|s| s.contains("img.dlsite.jp") && s.contains("work"))
                    .map(|s| {
                        if s.starts_with("//") {
                            format!("https:{}", s)
                        } else {
                            s.to_string()
                        }
                    })
                    .filter(|s| !s.is_empty())
                    .collect::<std::collections::HashSet<_>>()
                    .into_iter()
                    .collect();
                urls.extend(slider_re);
            }
            urls.dedup();
            urls.into_iter().take(8).collect()
        };

        // ── Description (HTML with potential inline images) ────────────────
        let (overview, overview_html) = {
            let selectors = [
                "#work_parts_area",
                ".work_parts_container",
                ".work_intro",
                "#work_description",
                ".work_parts",
            ];
            let mut plain = None;
            let mut html_frag = None;
            for s in &selectors {
                let qsel = sel(s);
                if let Some(el) = doc.select(&qsel).next() {
                    let inner = el.inner_html();
                    if !inner.trim().is_empty() {
                        // Plain text (for search/display fallback)
                        let txt: String = el.text().collect::<String>();
                        plain = Some(txt.trim().to_string());
                        // Keep HTML — fix protocol-relative image srcs
                        html_frag = Some(inner.replace("//img.dlsite.jp", "https://img.dlsite.jp"));
                        break;
                    }
                }
            }
            (plain, html_frag)
        };

        // ── Info table ───────────────────────────────────────────────────
        // DLsite uses table.work_outline with <th> / <td> pairs inside <tr>
        // Supports both English and Japanese header names
        let mut table_map: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        {
            let tr_sel = sel("table.work_outline tr");
            for row in doc.select(&tr_sel) {
                let th_sel = sel("th");
                let td_sel = sel("td");
                if let (Some(th), Some(td)) =
                    (row.select(&th_sel).next(), row.select(&td_sel).next())
                {
                    let key = th.text().collect::<String>().trim().to_string();
                    let val = td
                        .text()
                        .collect::<String>()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .trim()
                        .to_string();
                    if !key.is_empty() && !val.is_empty() {
                        table_map.insert(key, val);
                    }
                }
            }
        }

        let get_table = |keys: &[&str]| -> Option<String> {
            keys.iter().find_map(|k| table_map.get(*k).cloned())
        };

        let developer = get_table(&["Maker", "Circle", "メーカー", "サークル"])
            .or_else(|| text_of(&doc, "span.maker_name"));
        let circle = get_table(&["Circle", "サークル", "Maker", "メーカー"]);
        let release_date = get_table(&["Release date", "Sale date", "販売日", "リリース日"]);
        let last_updated = get_table(&["Update information", "更新情報"]);
        let series = get_table(&["Series name", "シリーズ名"]);
        let author = get_table(&["Author", "作者", "著者"]);
        let illustration = get_table(&["Illustration", "イラスト"]);
        let voice_actor = get_table(&["Voice Actor", "声優"]);
        let music = get_table(&["Music", "音楽"]);
        let age_rating = get_table(&["Age", "年齢指定", "対象年齢"]);
        let product_format = get_table(&["Product format", "作品形式"]);
        let file_format = get_table(&["File format", "ファイル形式"]);
        let file_size = get_table(&["File size", "ファイル容量"]);
        let language_dl = get_table(&["Supported languages", "対応言語"]);

        // ── Genres / Tags ────────────────────────────────────────────────
        let tags: Vec<String> = {
            // Try genre links, then table Genre row
            let tag_sel = sel(".work_genre a, #work_genre a, .genre_tag a, [id^='genre'] a");
            let from_links: Vec<String> = doc
                .select(&tag_sel)
                .map(|el| el.text().collect::<String>().trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            if !from_links.is_empty() {
                from_links
            } else {
                get_table(&["Genre", "ジャンル"])
                    .map(|s| s.split_whitespace().map(|t| t.to_string()).collect())
                    .unwrap_or_default()
            }
        };

        // ── Price ────────────────────────────────────────────────────────
        let price = text_of(&doc, ".price_table .price, .work_buy .price, .work_price")
            .or_else(|| get_table(&["Price", "価格"]));

        // ── Rating ───────────────────────────────────────────────────────
        // DLsite renders the rating client-side via Vue.js, so CSS selectors may
        // return the raw template literal "{{ product.rate_average_2dp }}".
        // Extract the real value directly from the JSON data block in the HTML.
        let rating_from_json = body.find("\"rate_average_2dp\":").and_then(|pos| {
            let rest = &body[pos + "\"rate_average_2dp\":".len()..];
            let end = rest
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(rest.len());
            let val = rest[..end].trim().to_string();
            if val.is_empty() || val == "0" || val == "0.0" {
                None
            } else {
                Some(val)
            }
        });

        let rating = text_of(
            &doc,
            ".star_rating .rate_average_star, .average_count, .work_rating .average",
        )
        .filter(|r| !r.contains("{"))
        .or(rating_from_json)
        .or_else(|| text_of(&doc, ".work_review_site_rating").filter(|r| !r.contains("{")));

        Ok(GameMetadata {
            source: "dlsite".into(),
            source_label: Some("DLsite".into()),
            source_url: url.clone(),
            title,
            version: None,
            developer,
            publisher: None,
            genres: Vec::new(),
            overview,
            overview_html,
            cover_url,
            screenshots,
            tags,
            relations: vec![],
            engine: None,
            os: None,
            language: language_dl,
            censored: None,
            release_date,
            last_updated,
            rating,
            price,
            circle,
            series,
            author,
            illustration,
            voice_actor,
            music,
            age_rating,
            product_format,
            file_format,
            file_size,
        })
    }
    .await;
    finalize_scrape_result("dlsite", "DLsite", &url, result)
}

// ── VNDB ───────────────────────────────────────────────────────────────────

fn parse_vndb_id_from_url(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    let host = u.host_str()?.to_lowercase();
    if !host.contains("vndb.org") {
        return None;
    }
    let seg = u
        .path_segments()?
        .find(|s| s.starts_with('v') && s[1..].chars().all(|c| c.is_ascii_digit()))?;
    Some(seg.to_string())
}

#[derive(Deserialize, Debug)]
struct VndbImage {
    url: Option<String>,
}

#[derive(Deserialize, Debug)]
struct VndbTag {
    rating: Option<f64>,
    name: Option<String>,
}

#[derive(Deserialize, Debug)]
struct VndbDeveloper {
    name: Option<String>,
    original: Option<String>,
}

#[derive(Deserialize, Debug)]
struct VndbRelation {
    relation: Option<String>,
    title: Option<String>,
    id: Option<String>,
}

#[derive(Deserialize, Debug)]
struct VndbItem {
    id: Option<String>,
    title: Option<String>,
    alttitle: Option<String>,
    description: Option<String>,
    released: Option<String>,
    image: Option<VndbImage>,
    screenshots: Option<Vec<VndbImage>>,
    tags: Option<Vec<VndbTag>>,
    developers: Option<Vec<VndbDeveloper>>,
    relations: Option<Vec<VndbRelation>>,
}

#[derive(Deserialize, Debug)]
struct VndbResponse {
    results: Option<Vec<VndbItem>>,
}

#[tauri::command]
pub async fn fetch_vndb_metadata(url: String) -> Result<GameMetadata, String> {
    let result = async {
        let vn_id = parse_vndb_id_from_url(&url)
            .ok_or_else(|| "Expected VNDB URL like https://vndb.org/v1234".to_string())?;

    let body = serde_json::json!({
        "filters": ["id", "=", vn_id],
        "fields": "id,title,alttitle,description,released,image.url,screenshots.url,tags.rating,tags.name,developers.name,developers.original,relations.relation,relations.title,relations.id"
    });

        let resp = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("VNDB Client failed: {}", e))?
            .post("https://api.vndb.org/kana/vn")
            .header("User-Agent", "LIBMALY/1.10.2")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("VNDB API request failed: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("VNDB API HTTP {}", resp.status()));
        }

        let parsed: VndbResponse = resp
            .json()
            .await
            .map_err(|e| format!("VNDB API parse failed: {}", e))?;
        let item = parsed
            .results
            .and_then(|mut r| if r.is_empty() { None } else { Some(r.remove(0)) })
            .ok_or_else(|| "VNDB entry not found".to_string())?;

    let title = item.title.clone().or(item.alttitle.clone());
    let cover_url = item.image.and_then(|i| i.url);
    let screenshots = item
        .screenshots
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| i.url)
        .take(8)
        .collect::<Vec<_>>();

    let mut tags = item
        .tags
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.rating.unwrap_or(0.0) >= 1.5)
        .filter_map(|t| t.name)
        .collect::<Vec<_>>();
    tags.sort();
    tags.dedup();

    let developer = item
        .developers
        .unwrap_or_default()
        .into_iter()
        .filter_map(|d| d.original.or(d.name))
        .next();

    let overview = item.description.and_then(|d| {
        let cleaned = d
            .replace("[spoiler]", "")
            .replace("[/spoiler]", "")
            .replace("[quote]", "")
            .replace("[/quote]", "")
            .replace("[b]", "")
            .replace("[/b]", "")
            .replace("[i]", "")
            .replace("[/i]", "")
            .replace("[url]", "")
            .replace("[/url]", "")
            .replace("[code]", "")
            .replace("[/code]", "")
            .trim()
            .to_string();
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    });

    let relations = item
        .relations
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let rel = r.relation.unwrap_or_else(|| "related".to_string());
            let title = r.title.unwrap_or_else(|| "Unknown".to_string());
            match r.id {
                Some(id) => format!("{rel}: {title} ({id})"),
                None => format!("{rel}: {title}"),
            }
        })
        .take(12)
        .collect::<Vec<_>>();

        Ok(GameMetadata {
            source: "vndb".into(),
            source_label: Some("VNDB".into()),
            source_url: url.clone(),
            title,
            version: None,
            developer,
            publisher: None,
            genres: Vec::new(),
            overview,
            overview_html: None,
            cover_url,
            screenshots,
            tags,
            relations,
            engine: None,
            os: None,
            language: None,
            censored: None,
            release_date: item.released.filter(|d| !d.is_empty() && d != "null"),
            last_updated: None,
            rating: None,
            price: None,
            circle: None,
            series: None,
            author: None,
            illustration: None,
            voice_actor: None,
            music: None,
            age_rating: None,
            product_format: None,
            file_format: None,
            file_size: None,
        })
    }
    .await;
    finalize_scrape_result("vndb", "VNDB", &url, result)
}

fn canonicalize_store_url(raw: &str) -> String {
    if let Ok(mut u) = reqwest::Url::parse(raw) {
        u.set_fragment(None);
        return u.to_string();
    }
    raw.trim().to_string()
}

fn absolutize_url(base: &str, raw: &str) -> String {
    let candidate = raw.trim();
    if candidate.is_empty() {
        return String::new();
    }
    if candidate.starts_with("http://") || candidate.starts_with("https://") {
        return candidate.to_string();
    }
    if candidate.starts_with("//") {
        return format!("https:{candidate}");
    }
    if let Ok(base_url) = reqwest::Url::parse(base) {
        if let Ok(joined) = base_url.join(candidate) {
            return joined.to_string();
        }
    }
    candidate.to_string()
}

fn extract_meta(doc: &Html, key: &str) -> Option<String> {
    let selector = format!("meta[property=\"{key}\"], meta[name=\"{key}\"]");
    let s = sel(&selector);
    doc.select(&s)
        .filter_map(|m| m.value().attr("content"))
        .map(|x| x.trim().to_string())
        .find(|x| !x.is_empty())
}

fn text_first(doc: &Html, selectors: &[&str]) -> Option<String> {
    for s in selectors {
        if let Some(v) = text_of(doc, s) {
            let cleaned = v.trim().to_string();
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    None
}

fn split_keywords_to_tags(raw: &str) -> Vec<String> {
    let mut out = Vec::<String>::new();
    for t in raw
        .split(',')
        .map(|x| x.trim())
        .filter(|x| !x.is_empty())
        .take(24)
    {
        let val = t.to_string();
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&val)) {
            out.push(val);
        }
    }
    out
}

fn source_from_url(url: &str) -> Option<(&'static str, &'static str)> {
    let u = reqwest::Url::parse(url).ok()?;
    let host = u.host_str()?.to_lowercase();
    if host.contains("mangagamer.com") {
        return Some(("mangagamer", "MangaGamer"));
    }
    if host.contains("johren.net") {
        return Some(("johren", "Johren"));
    }
    if host.contains("fakku.net") {
        return Some(("fakku", "FAKKU"));
    }
    if host.contains("itch.io") {
        return Some(("itchio", "itch.io"));
    }
    None
}

async fn fetch_store_metadata(url: String) -> Result<GameMetadata, String> {
    let (source_id, source_label) =
        source_from_url(&url).ok_or_else(|| "Unsupported store URL".to_string())?;
    let source_url = canonicalize_store_url(&url);
    let result = async {
        let client = if source_id == "fakku" {
            fakku_http()
        } else {
            reqwest::Client::new()
        };
        let resp = client
            .get(&source_url)
            .header("User-Agent", "LIBMALY/1.3")
            .send()
            .await
            .map_err(|e| format!("{source_label} request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("{source_label} HTTP {}", resp.status()));
        }
        let body = resp
            .text()
            .await
            .map_err(|e| format!("{source_label} body parse failed: {e}"))?;
        let doc = Html::parse_document(&body);

        let title = extract_meta(&doc, "og:title")
            .or_else(|| extract_meta(&doc, "twitter:title"))
            .or_else(|| {
                text_first(
                    &doc,
                    &["h1.product-title", "h1[itemprop='name']", "h1.title", "h1"],
                )
            });

        let overview = extract_meta(&doc, "og:description")
            .or_else(|| extract_meta(&doc, "twitter:description"))
            .or_else(|| extract_meta(&doc, "description"))
            .or_else(|| {
                text_first(
                    &doc,
                    &[
                        ".product-description",
                        ".entry-content",
                        ".description",
                        "[itemprop='description']",
                    ],
                )
            });

        let cover_url = extract_meta(&doc, "og:image")
            .or_else(|| extract_meta(&doc, "twitter:image"))
            .map(|x| absolutize_url(&source_url, &x));

        let mut screenshots = Vec::<String>::new();
        let mut seen = HashSet::<String>::new();
        for src in [
            "img.product-gallery__image",
            ".product-gallery img",
            ".gallery img",
            ".thumbnails img",
            ".swiper-slide img",
            ".slick-slide img",
            "img",
        ] {
            let s = sel(src);
            for img in doc.select(&s) {
                let raw = img
                    .value()
                    .attr("data-src")
                    .or_else(|| img.value().attr("data-original"))
                    .or_else(|| img.value().attr("src"))
                    .unwrap_or("")
                    .trim();
                if raw.is_empty() {
                    continue;
                }
                let abs = absolutize_url(&source_url, raw);
                let l = abs.to_lowercase();
                if l.contains("logo") || l.contains("icon") || l.contains("avatar") {
                    continue;
                }
                if seen.insert(l) {
                    screenshots.push(abs);
                    if screenshots.len() >= 8 {
                        break;
                    }
                }
            }
            if screenshots.len() >= 8 {
                break;
            }
        }
        if let Some(cover) = &cover_url {
            screenshots.retain(|s| s != cover);
        }

        let mut tags = Vec::<String>::new();
        if let Some(kw) = extract_meta(&doc, "keywords") {
            tags.extend(split_keywords_to_tags(&kw));
        }
        for selector in [
            "a[rel='tag']",
            ".tag a",
            ".tags a",
            ".genre a",
            ".categories a",
        ] {
            let s = sel(selector);
            for el in doc.select(&s) {
                let txt = el.text().collect::<String>().trim().to_string();
                if txt.len() < 2 {
                    continue;
                }
                if !tags.iter().any(|x| x.eq_ignore_ascii_case(&txt)) {
                    tags.push(txt);
                }
                if tags.len() >= 24 {
                    break;
                }
            }
            if tags.len() >= 24 {
                break;
            }
        }

        let developer = text_first(
            &doc,
            &[
                "[itemprop='brand']",
                ".maker a",
                ".developer a",
                ".developer",
                ".brand",
                ".circle a",
            ],
        );
        let release_date = text_first(
            &doc,
            &[
                "time[itemprop='datePublished']",
                "time[datetime]",
                ".release-date",
                ".date",
                ".product-release",
            ],
        );
        let price = text_first(&doc, &[".price", "[itemprop='price']", ".product-price"]);

        Ok(GameMetadata {
            source: source_id.to_string(),
            source_label: Some(source_label.to_string()),
            source_url: source_url.clone(),
            title,
            version: None,
            developer,
            publisher: None,
            genres: Vec::new(),
            overview,
            overview_html: None,
            cover_url,
            screenshots,
            tags,
            relations: Vec::new(),
            engine: None,
            os: None,
            language: None,
            censored: None,
            release_date,
            last_updated: None,
            rating: None,
            price,
            circle: None,
            series: None,
            author: None,
            illustration: None,
            voice_actor: None,
            music: None,
            age_rating: None,
            product_format: None,
            file_format: None,
            file_size: None,
        })
    }
    .await;
    finalize_scrape_result(source_id, source_label, &source_url, result)
}

#[tauri::command]
pub async fn fetch_mangagamer_metadata(url: String) -> Result<GameMetadata, String> {
    fetch_store_metadata(url).await
}

#[tauri::command]
pub async fn fetch_johren_metadata(url: String) -> Result<GameMetadata, String> {
    fetch_store_metadata(url).await
}

#[tauri::command]
pub async fn fetch_fakku_metadata(url: String) -> Result<GameMetadata, String> {
    fetch_store_metadata(url).await
}

// ── itch.io ────────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn fetch_itchio_metadata(url: String) -> Result<GameMetadata, String> {
    let normalized_url = canonicalize_store_url(&url);
    let result = async {
        let resp = reqwest::Client::new()
            .get(&normalized_url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await
            .map_err(|e| format!("itch.io request failed: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("itch.io HTTP {}", resp.status()));
        }

        let body = resp.text().await.map_err(|e| e.to_string())?;
        let doc = Html::parse_document(&body);

        // ── Title ────────────────────────────────────────────────────────
        let title = extract_meta(&doc, "og:title")
            .or_else(|| text_first(&doc, &["h1.game_title", "h1"]));

        // ── Cover ────────────────────────────────────────────────────────
        let cover_url = extract_meta(&doc, "og:image")
            .map(|x| absolutize_url(&normalized_url, &x));

        // ── Screenshots ──────────────────────────────────────────────────
        let mut screenshots = Vec::<String>::new();
        let mut seen = HashSet::<String>::new();
        for selector in [
            ".screenshot_list img",
            ".game_media img",
            ".screenshot img",
            ".game_screenshots img",
        ] {
            let s = sel(selector);
            for img in doc.select(&s) {
                let raw = img
                    .value()
                    .attr("data-src")
                    .or_else(|| img.value().attr("src"))
                    .unwrap_or("")
                    .trim();
                if raw.is_empty() {
                    continue;
                }
                let abs = absolutize_url(&normalized_url, raw);
                if seen.insert(abs.clone()) {
                    screenshots.push(abs);
                    if screenshots.len() >= 8 {
                        break;
                    }
                }
            }
            if screenshots.len() >= 8 {
                break;
            }
        }
        if let Some(cover) = &cover_url {
            screenshots.retain(|s| s != cover);
        }

        // ── Overview ───────────────────────────────────────────────────
        let overview = extract_meta(&doc, "og:description")
            .or_else(|| text_first(&doc, &[".game_description", ".formatted_description", ".game_text"]));

        // ── Developer ────────────────────────────────────────────────────
        let developer = text_first(&doc, &[".game_author a", ".developer_link", ".user_name", "[data-actor_name]"]);

        // ── Tags ─────────────────────────────────────────────────────────
        let mut tags = Vec::<String>::new();
        let tag_sel = sel(".game_tags a, .tags a");
        for el in doc.select(&tag_sel) {
            let txt = el.text().collect::<String>().trim().to_string();
            if txt.len() < 2 {
                continue;
            }
            if !tags.iter().any(|x| x.eq_ignore_ascii_case(&txt)) {
                tags.push(txt);
            }
            if tags.len() >= 24 {
                break;
            }
        }

        // ── Price ────────────────────────────────────────────────────────
        let price = text_first(&doc, &[".buy_row .price", ".price_tag", ".game_price", ".buy_price"]);

        // ── Release date ─────────────────────────────────────────────────
        let release_date = text_first(&doc, &[".published_at", ".release_date", "time[datetime]"]);

        // ── Engine (sometimes present in details) ────────────────────────
        let engine = text_first(&doc, &[".game_engine", ".engine_tag"]);

        Ok(GameMetadata {
            source: "itchio".into(),
            source_label: Some("itch.io".into()),
            source_url: normalized_url.clone(),
            title,
            version: None,
            developer,
            publisher: None,
            genres: Vec::new(),
            overview,
            overview_html: None,
            cover_url,
            screenshots,
            tags,
            relations: Vec::new(),
            engine,
            os: None,
            language: None,
            censored: None,
            release_date,
            last_updated: None,
            rating: None,
            price,
            circle: None,
            series: None,
            author: None,
            illustration: None,
            voice_actor: None,
            music: None,
            age_rating: None,
            product_format: None,
            file_format: None,
            file_size: None,
        })
    }
    .await;
    finalize_scrape_result("itchio", "itch.io", &normalized_url, result)
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct SearchResultItem {
    pub title: String,
    pub url: String,
    pub cover_url: Option<String>,
    pub source: String,
}

fn normalize_search_query(raw: &str) -> String {
    // Remove bracketed segments and normalize separators to spaces.
    let mut out = String::with_capacity(raw.len());
    let mut depth_round = 0i32;
    let mut depth_square = 0i32;
    for ch in raw.chars() {
        match ch {
            '(' => depth_round += 1,
            ')' => depth_round = (depth_round - 1).max(0),
            '[' => depth_square += 1,
            ']' => depth_square = (depth_square - 1).max(0),
            _ if depth_round > 0 || depth_square > 0 => {}
            '_' | '-' | '~' | ':' | ';' | '|' => out.push(' '),
            _ => out.push(ch),
        }
    }
    let compact = out
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string();
    if compact.is_empty() {
        raw.trim().to_string()
    } else {
        compact
    }
}

fn build_query_variants(query: &str) -> Vec<String> {
    let mut v = Vec::<String>::new();
    let base = query.trim();
    if base.is_empty() {
        return v;
    }
    v.push(base.to_string());

    let norm = normalize_search_query(base);
    if !norm.is_empty() && !v.iter().any(|x| x.eq_ignore_ascii_case(&norm)) {
        v.push(norm.clone());
    }

    // "Summer Memories" often maps to "Summer Memories Plus" on F95.
    if !norm.to_lowercase().contains(" plus") {
        let plus = format!("{norm} Plus");
        if !v.iter().any(|x| x.eq_ignore_ascii_case(&plus)) {
            v.push(plus);
        }
    } else {
        let no_plus = norm
            .replace(" Plus", "")
            .replace(" plus", "")
            .trim()
            .to_string();
        if !no_plus.is_empty() && !v.iter().any(|x| x.eq_ignore_ascii_case(&no_plus)) {
            v.push(no_plus);
        }
    }

    // Add a shorter query fallback: first 2-3 words.
    let parts = norm.split_whitespace().collect::<Vec<_>>();
    if parts.len() >= 3 {
        let short3 = parts[..3].join(" ");
        if !v.iter().any(|x| x.eq_ignore_ascii_case(&short3)) {
            v.push(short3);
        }
    }
    if parts.len() >= 2 {
        let short2 = parts[..2].join(" ");
        if !v.iter().any(|x| x.eq_ignore_ascii_case(&short2)) {
            v.push(short2);
        }
    }

    v
}

#[derive(Deserialize, Debug)]
struct VndbAliasItem {
    title: Option<String>,
    alttitle: Option<String>,
}

#[derive(Deserialize, Debug)]
struct VndbAliasResponse {
    results: Option<Vec<VndbAliasItem>>,
}

async fn fetch_vndb_alias_queries(query: &str) -> Vec<String> {
    let body = serde_json::json!({
        "filters": ["search", "=", query],
        "fields": "title,alttitle",
        "results": 5
    });
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(8))
        .build()
    {
        Ok(c) => c,
        _ => return Vec::new(),
    };

    let resp = match client
        .post("https://api.vndb.org/kana/vn")
        .header("User-Agent", "LIBMALY/1.10.2")
        .json(&body)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let parsed: VndbAliasResponse = match resp.json().await {
        Ok(p) => p,
        Err(_) => return Vec::new(),
    };

    let mut out = Vec::<String>::new();
    for item in parsed.results.unwrap_or_default().into_iter().take(5) {
        for s in [item.title, item.alttitle].into_iter().flatten() {
            let s = normalize_search_query(&s);
            if s.len() >= 2 && !out.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                out.push(s);
            }
        }
    }
    out
}

async fn fetch_f95checker_suggestions(query: &str) -> Vec<SearchResultItem> {
    let encoded = urlencoding::encode(query);
    let candidates = [
        format!("https://api.f95checker.dev/search?query={encoded}"),
        format!("https://api.f95checker.dev/search?q={encoded}"),
        format!("https://api.f95checker.dev/v1/search?query={encoded}"),
        format!("https://api.f95checker.dev/v1/search?q={encoded}"),
    ];

    for url in candidates {
        let resp = match reqwest::Client::new()
            .get(&url)
            .header("User-Agent", "LIBMALY/1.3")
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };

        let value: serde_json::Value = match resp.json().await {
            Ok(v) => v,
            Err(_) => continue,
        };

        let arr_opt = value
            .as_array()
            .cloned()
            .or_else(|| value.get("results").and_then(|v| v.as_array()).cloned())
            .or_else(|| value.get("items").and_then(|v| v.as_array()).cloned())
            .or_else(|| value.get("data").and_then(|v| v.as_array()).cloned());

        let Some(arr) = arr_opt else { continue };
        let mut out = Vec::<SearchResultItem>::new();
        for item in arr.into_iter().take(8) {
            let obj = match item.as_object() {
                Some(o) => o,
                None => continue,
            };

            let title = obj
                .get("title")
                .and_then(|v| v.as_str())
                .or_else(|| obj.get("name").and_then(|v| v.as_str()))
                .unwrap_or("Unknown")
                .trim()
                .to_string();
            let mut link = obj
                .get("url")
                .and_then(|v| v.as_str())
                .or_else(|| obj.get("thread_url").and_then(|v| v.as_str()))
                .or_else(|| obj.get("link").and_then(|v| v.as_str()))
                .unwrap_or("")
                .trim()
                .to_string();

            if link.is_empty() {
                if let Some(id) = obj
                    .get("thread_id")
                    .and_then(|v| v.as_u64())
                    .or_else(|| obj.get("id").and_then(|v| v.as_u64()))
                {
                    link = format!("https://f95zone.to/threads/{id}/");
                }
            }
            if !link.contains("f95zone.to/threads") {
                continue;
            }

            let cover_url = obj
                .get("cover")
                .and_then(|v| v.as_str())
                .or_else(|| obj.get("image").and_then(|v| v.as_str()))
                .or_else(|| obj.get("poster").and_then(|v| v.as_str()))
                .map(|s| s.to_string());

            out.push(SearchResultItem {
                title,
                url: normalize_f95_thread_url(&link),
                cover_url,
                source: "F95zone".into(),
            });
        }
        if !out.is_empty() {
            return out;
        }
    }

    Vec::new()
}

fn normalize_store_suggestion_url(url: &str, source: &str) -> String {
    let mut u = canonicalize_store_url(url);
    if let Ok(mut parsed) = reqwest::Url::parse(&u) {
        let host = parsed.host_str().unwrap_or_default().to_lowercase();
        if source == "MangaGamer" && host.contains("mangagamer.com") {
            // Prefer stable detail pages.
            let keep_query = parsed.query_pairs().any(|(k, _)| k == "product_code");
            if !keep_query {
                parsed.set_query(None);
            }
            u = parsed.to_string();
        } else if source == "Johren" || source == "FAKKU" {
            parsed.set_query(None);
            u = parsed.to_string();
        }
    }
    u
}

async fn fetch_ddg_site_suggestions(
    query: &str,
    site: &str,
    source: &str,
    limit: usize,
    search_engine: &str,
) -> Vec<SearchResultItem> {
    // Check cache first (5 minute TTL)
    let cache_key = format!("{}:{}:{}:{}", search_engine, site, query, source);
    if let Some(cached) = SEARCH_CACHE.lock().unwrap().get(&cache_key, 300) {
        return cached;
    }

    // Check rate limit (2 seconds minimum between requests per search engine)
    if !SEARCH_CACHE
        .lock()
        .unwrap()
        .check_rate_limit(search_engine, 2)
    {
        return Vec::new(); // Rate limited, return empty
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .connect_timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();

    let (resp, parse_engine) = match search_engine {
        "google" => {
            let resp = match client
                .get("https://www.google.com/search")
                .header("User-Agent", "Mozilla/5.0")
                .query(&[("q", &format!("site:{} {}", site, query))])
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => return Vec::new(),
            };
            (resp, "google")
        }
        "bing" => {
            let resp = match client
                .get("https://www.bing.com/search")
                .header("User-Agent", "Mozilla/5.0")
                .query(&[("q", &format!("site:{} {}", site, query))])
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => return Vec::new(),
            };
            (resp, "bing")
        }
        "brave" => {
            let resp = match client
                .get("https://search.brave.com/search")
                .header("User-Agent", "Mozilla/5.0")
                .query(&[("q", &format!("site:{} {}", site, query))])
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => return Vec::new(),
            };
            (resp, "brave")
        }
        _ => {
            // DuckDuckGo: use POST for faster performance
            let ddg_body = format!("q=site:{}+{}", site, urlencoding::encode(query));
            let resp = match client
                .post("https://lite.duckduckgo.com/lite/")
                .header("User-Agent", "Mozilla/5.0")
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(ddg_body)
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => return Vec::new(),
            };
            (resp, "duckduckgo")
        }
    };

    let body = match resp.text().await {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    let doc = Html::parse_document(&body);

    // Use specific selectors for each search engine
    let results: Vec<(String, String)> = match parse_engine {
        "google" => doc
            .select(&sel("div.g a[href]"))
            .filter_map(|el| {
                let url = el.attr("href").unwrap_or("").trim().to_string();
                let title = el.text().collect::<String>().trim().to_string();
                if !url.is_empty() && !title.is_empty() && url.to_lowercase().contains(site) {
                    Some((url, title))
                } else {
                    None
                }
            })
            .collect(),
        "bing" => doc
            .select(&sel("li.b_algo h2 a[href]"))
            .filter_map(|el| {
                let url = el.attr("href").unwrap_or("").trim().to_string();
                let title = el.text().collect::<String>().trim().to_string();
                if !url.is_empty() && !title.is_empty() && url.to_lowercase().contains(site) {
                    Some((url, title))
                } else {
                    None
                }
            })
            .collect(),
        "brave" => doc
            .select(&sel("div.web-result a[href]"))
            .filter_map(|el| {
                let url = el.attr("href").unwrap_or("").trim().to_string();
                let title = el.text().collect::<String>().trim().to_string();
                if !url.is_empty() && !title.is_empty() && url.to_lowercase().contains(site) {
                    Some((url, title))
                } else {
                    None
                }
            })
            .collect(),
        _ => {
            // DuckDuckGo: use the original selector
            doc.select(&sel(".result-link"))
                .filter_map(|el| {
                    let url = el.attr("href").unwrap_or("").trim().to_string();
                    let title = el.text().collect::<String>().trim().to_string();
                    if !url.is_empty() && !title.is_empty() && url.to_lowercase().contains(site) {
                        Some((url, title))
                    } else {
                        None
                    }
                })
                .collect()
        }
    };

    let mut out = Vec::<SearchResultItem>::new();
    for (url, title) in results {
        if out.len() >= limit {
            break;
        }
        out.push(SearchResultItem {
            title,
            url: normalize_store_suggestion_url(&url, source),
            cover_url: None,
            source: source.to_string(),
        });
    }

    // Cache the results
    SEARCH_CACHE.lock().unwrap().set(cache_key, out.clone());

    out
}

#[tauri::command]
pub async fn search_suggest_links(
    query: String,
    search_engine: Option<String>,
) -> Result<Vec<SearchResultItem>, String> {
    let search_engine = search_engine.unwrap_or_else(|| "duckduckgo".to_string());
    let mut results = Vec::new();
    let mut seen_urls = std::collections::HashSet::<String>::new();
    let cache_key = normalize_search_query(&query).to_lowercase();

    let mut queries = build_query_variants(&query);
    let alias_queries = fetch_vndb_alias_queries(&query).await;
    for q in alias_queries {
        if !queries.iter().any(|x| x.eq_ignore_ascii_case(&q)) {
            queries.push(q);
        }
    }
    queries.truncate(8);

    let mut push_result = |item: SearchResultItem| -> bool {
        let key = item.url.trim().to_lowercase();
        if key.is_empty() || !seen_urls.insert(key) {
            return false;
        }
        results.push(item);
        true
    };

    // DLsite query (try multiple variants)
    let mut dl_count = 0usize;
    for q in &queries {
        if dl_count >= 4 {
            break;
        }
        let dlsite_url = format!(
            "https://www.dlsite.com/home/fsr/=/keyword/{}",
            urlencoding::encode(q)
        );
        if let Ok(resp) = dlsite_http()
            .get(&dlsite_url)
            .header("Accept-Language", "en-US,en;q=0.9,ja;q=0.8")
            .send()
            .await
        {
            if let Ok(body) = resp.text().await {
                let doc = Html::parse_document(&body);
                let item_sel = sel(".search_result_img_box_inner");
                for el in doc.select(&item_sel) {
                    if dl_count >= 4 {
                        break;
                    }
                    let a_sel = sel("a");
                    let img_sel = sel("img");
                    if let Some(a) = el.select(&a_sel).next() {
                        let title = a
                            .attr("title")
                            .or_else(|| {
                                let img = el.select(&img_sel).next()?;
                                img.attr("alt")
                            })
                            .unwrap_or("Unknown")
                            .to_string();
                        let url = a.attr("href").unwrap_or("").to_string();
                        let cover_url =
                            el.select(&img_sel)
                                .next()
                                .and_then(|i| i.attr("src"))
                                .map(|s| {
                                    if s.starts_with("//") {
                                        format!("https:{}", s)
                                    } else {
                                        s.to_string()
                                    }
                                });
                        if !url.is_empty()
                            && !url.contains("category")
                            && push_result(SearchResultItem {
                                title,
                                url,
                                cover_url,
                                source: "DLsite".into(),
                            })
                        {
                            dl_count += 1;
                        }
                    }
                }
            }
        }
    }

    // DuckDuckGo lite for F95zone (try multiple variants)
    let mut f95_count = 0usize;
    for q in &queries {
        if f95_count >= 4 {
            break;
        }
        // Prefer F95Checker API (stable cache/index), then fallback to DDG for misses.
        for item in fetch_f95checker_suggestions(q).await.into_iter() {
            if f95_count >= 4 {
                break;
            }
            if push_result(item) {
                f95_count += 1;
            }
        }
        if f95_count >= 4 {
            break;
        }

        let ddg_body = format!("q=site:f95zone.to+{}", urlencoding::encode(q));
        if let Ok(resp) = reqwest::Client::new()
            .post("https://lite.duckduckgo.com/lite/")
            .header("User-Agent", "Mozilla/5.0")
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(ddg_body)
            .send()
            .await
        {
            if let Ok(body) = resp.text().await {
                let doc = Html::parse_document(&body);
                let a_sel = sel(".result-link");
                for el in doc.select(&a_sel) {
                    if f95_count >= 4 {
                        break;
                    }
                    let url = el.attr("href").unwrap_or("").to_string();
                    if url.contains("f95zone.to/threads") {
                        let title = el.text().collect::<String>().trim().to_string();
                        if push_result(SearchResultItem {
                            title,
                            url: normalize_f95_thread_url(&url),
                            cover_url: None,
                            source: "F95zone".into(),
                        }) {
                            f95_count += 1;
                        }
                    }
                }
            }
        }
    }

    // VNDB direct API suggestions (stable, avoids DDG inconsistencies)
    let mut vndb_count = 0usize;
    for q in &queries {
        if vndb_count >= 5 {
            break;
        }
        let body = serde_json::json!({
            "filters": ["search", "=", q],
            "fields": "id,title,image.url",
            "results": 6
        });
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        if let Ok(resp) = client
            .post("https://api.vndb.org/kana/vn")
            .header("User-Agent", "LIBMALY/1.10.2")
            .json(&body)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(parsed) = resp.json::<VndbResponse>().await {
                    for item in parsed.results.unwrap_or_default() {
                        if vndb_count >= 5 {
                            break;
                        }
                        let Some(id) = item.id.clone() else {
                            continue;
                        };
                        let title = item
                            .title
                            .clone()
                            .or(item.alttitle.clone())
                            .unwrap_or_else(|| id.clone());
                        let url = format!("https://vndb.org/{id}");
                        let cover_url = item.image.and_then(|i| i.url);
                        if push_result(SearchResultItem {
                            title,
                            url,
                            cover_url,
                            source: "VNDB".into(),
                        }) {
                            vndb_count += 1;
                        }
                    }
                }
            }
        }
    }

    // MangaGamer suggestions via search engine site search.
    let mut mg_count = 0usize;
    for q in &queries {
        if mg_count >= 3 {
            break;
        }
        for item in
            fetch_ddg_site_suggestions(q, "mangagamer.com", "MangaGamer", 3, &search_engine).await
        {
            if mg_count >= 3 {
                break;
            }
            if push_result(item) {
                mg_count += 1;
            }
        }
    }

    // Johren suggestions via search engine site search.
    let mut johren_count = 0usize;
    for q in &queries {
        if johren_count >= 3 {
            break;
        }
        for item in fetch_ddg_site_suggestions(q, "johren.net", "Johren", 3, &search_engine).await {
            if johren_count >= 3 {
                break;
            }
            if push_result(item) {
                johren_count += 1;
            }
        }
    }

    // FAKKU suggestions via search engine site search.
    let mut fakku_count = 0usize;
    for q in &queries {
        if fakku_count >= 3 {
            break;
        }
        for item in fetch_ddg_site_suggestions(q, "fakku.net", "FAKKU", 3, &search_engine).await {
            if fakku_count >= 3 {
                break;
            }
            if push_result(item) {
                fakku_count += 1;
            }
        }
    }

    // itch.io suggestions via search engine site search.
    let mut itchio_count = 0usize;
    for q in &queries {
        if itchio_count >= 3 {
            break;
        }
        for item in fetch_ddg_site_suggestions(q, "itch.io", "itch.io", 3, &search_engine).await {
            if itchio_count >= 3 {
                break;
            }
            if push_result(item) {
                itchio_count += 1;
            }
        }
    }

    // Cache successful lookups to shield against transient DDG failures on repeated queries.
    if !results.is_empty() && !cache_key.is_empty() {
        suggest_cache()
            .lock()
            .unwrap()
            .insert(cache_key.clone(), results.clone());
    }

    // If all live sources failed, fall back to last successful cached result for this query.
    if results.is_empty() && !cache_key.is_empty() {
        if let Some(cached) = suggest_cache().lock().unwrap().get(&cache_key).cloned() {
            return Ok(cached);
        }
    }

    Ok(results)
}

// ── Third-party API Key Storage ───────────────────────────────────────────────

fn api_keys_path() -> PathBuf {
    app_data_root().join("api_keys.json")
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct ApiKeys {
    igdb_client_id: Option<String>,
    igdb_client_secret: Option<String>,
    rawg_api_key: Option<String>,
    mobygames_api_key: Option<String>,
    itch_io_api_key: Option<String>,
    steamgriddb_api_key: Option<String>,
}

fn api_key_vault_name(provider: &str) -> Option<&'static str> {
    match provider {
        "igdb_client_id" => Some("api::igdb_client_id"),
        "igdb_client_secret" => Some("api::igdb_client_secret"),
        "rawg" => Some("api::rawg"),
        "mobygames" => Some("api::mobygames"),
        "itch_io" => Some("api::itch_io"),
        "steamgriddb" => Some("api::steamgriddb"),
        _ => None,
    }
}

fn legacy_api_key_value(keys: &ApiKeys, provider: &str) -> Option<String> {
    match provider {
        "igdb_client_id" => keys.igdb_client_id.clone(),
        "igdb_client_secret" => keys.igdb_client_secret.clone(),
        "rawg" => keys.rawg_api_key.clone(),
        "mobygames" => keys.mobygames_api_key.clone(),
        "itch_io" => keys.itch_io_api_key.clone(),
        "steamgriddb" => keys.steamgriddb_api_key.clone(),
        _ => None,
    }
}

fn load_api_keys() -> ApiKeys {
    let path = api_keys_path();
    if path.exists() {
        if let Ok(f) = std::fs::File::open(&path) {
            if let Ok(keys) = serde_json::from_reader::<_, ApiKeys>(f) {
                return keys;
            }
        }
    }
    ApiKeys::default()
}

#[tauri::command]
pub fn set_api_key(provider: String, key: String) -> Result<(), String> {
    let Some(vault_name) = api_key_vault_name(&provider) else {
        return Err(format!("Unknown provider: {}", provider));
    };
    if key.trim().is_empty() {
        vault::delete_secret(vault_name)?;
    } else {
        vault::set_secret(vault_name, &key)?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_api_key(provider: String) -> Option<String> {
    let vault_name = api_key_vault_name(&provider)?;
    if let Ok(Some(value)) = vault::get_secret(vault_name) {
        return Some(value);
    }
    let keys = load_api_keys();
    let legacy = legacy_api_key_value(&keys, &provider);
    if let Some(ref value) = legacy {
        let _ = vault::set_secret(vault_name, value);
        let _ = std::fs::remove_file(api_keys_path());
    }
    legacy
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct SteamGridDbArtworkResult {
    pub game_name: Option<String>,
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
    pub logo_url: Option<String>,
    pub icon_url: Option<String>,
    pub cover_choices: Vec<String>,
    pub hero_choices: Vec<String>,
    pub logo_choices: Vec<String>,
    pub icon_choices: Vec<String>,
}

fn sgdb_pick_id_from_response(value: &serde_json::Value) -> Option<i64> {
    if let Some(id) = value
        .get("data")
        .and_then(|d| d.get("id"))
        .and_then(|v| v.as_i64())
    {
        return Some(id);
    }
    value
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("id"))
        .and_then(|v| v.as_i64())
}

fn sgdb_pick_name_from_response(value: &serde_json::Value) -> Option<String> {
    if let Some(name) = value
        .get("data")
        .and_then(|d| d.get("name"))
        .and_then(|v| v.as_str())
    {
        return Some(name.to_string());
    }
    value
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("name"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn sgdb_extract_urls(value: &serde_json::Value) -> Vec<String> {
    let mut urls = Vec::<String>::new();
    if let Some(items) = value.get("data").and_then(|d| d.as_array()) {
        for item in items {
            let picked = item
                .get("url")
                .and_then(|v| v.as_str())
                .or_else(|| item.get("thumb").and_then(|v| v.as_str()))
                .or_else(|| item.get("image").and_then(|v| v.as_str()));
            if let Some(url) = picked {
                let normalized = url.trim();
                if !normalized.is_empty() && !urls.iter().any(|u| u == normalized) {
                    urls.push(normalized.to_string());
                }
            }
        }
    }
    urls
}

#[tauri::command]
pub async fn fetch_steamgriddb_artwork(
    query: String,
    steam_app_id: Option<String>,
) -> Result<SteamGridDbArtworkResult, String> {
    let key =
        get_api_key("steamgriddb".to_string()).ok_or("SteamGridDB API key is not configured")?;
    let key = key.trim();
    if key.is_empty() {
        return Err("SteamGridDB API key is empty".to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("LIBMALY/1.10.2 (SteamGridDB Artwork Sync)")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

    let mut game_id: Option<i64> = None;
    let mut game_name: Option<String> = None;

    if let Some(app_id) = steam_app_id
        .as_ref()
        .map(|x| x.trim())
        .filter(|x| !x.is_empty())
    {
        let steam_url = format!("https://www.steamgriddb.com/api/v2/games/steam/{app_id}");
        if let Ok(resp) = client
            .get(&steam_url)
            .header("Authorization", format!("Bearer {key}"))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(value) = resp.json::<serde_json::Value>().await {
                    game_id = sgdb_pick_id_from_response(&value);
                    game_name = sgdb_pick_name_from_response(&value);
                }
            }
        }
    }

    if game_id.is_none() {
        let trimmed_query = query.trim();
        if trimmed_query.is_empty() {
            return Err("Game query is empty and Steam App ID is unavailable".to_string());
        }
        let search_url = format!(
            "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
            urlencoding::encode(trimmed_query)
        );
        let search_resp = client
            .get(&search_url)
            .header("Authorization", format!("Bearer {key}"))
            .send()
            .await
            .map_err(|e| format!("SteamGridDB search failed: {}", e))?;

        if !search_resp.status().is_success() {
            return Err(format!(
                "SteamGridDB search failed with HTTP {}",
                search_resp.status()
            ));
        }

        let search_value = search_resp
            .json::<serde_json::Value>()
            .await
            .map_err(|e| format!("Failed to parse SteamGridDB search response: {}", e))?;
        game_id = sgdb_pick_id_from_response(&search_value);
        game_name = sgdb_pick_name_from_response(&search_value);
    }

    let Some(game_id) = game_id else {
        return Err("SteamGridDB could not find a matching game".to_string());
    };

    let auth_header = format!("Bearer {key}");
    let fetch_asset = |path: &str| {
        let url = format!("https://www.steamgriddb.com/api/v2/{path}/game/{game_id}");
        let client = client.clone();
        let auth_header = auth_header.clone();
        async move {
            let resp = client
                .get(&url)
                .header("Authorization", auth_header)
                .send()
                .await;
            match resp {
                Ok(ok) if ok.status().is_success() => ok
                    .json::<serde_json::Value>()
                    .await
                    .map(|v| sgdb_extract_urls(&v))
                    .unwrap_or_default(),
                _ => Vec::new(),
            }
        }
    };

    let cover_choices = fetch_asset("grids").await;
    let hero_choices = fetch_asset("heroes").await;
    let logo_choices = fetch_asset("logos").await;
    let icon_choices = fetch_asset("icons").await;

    Ok(SteamGridDbArtworkResult {
        game_name,
        cover_url: cover_choices.first().cloned(),
        hero_url: hero_choices.first().cloned(),
        logo_url: logo_choices.first().cloned(),
        icon_url: icon_choices.first().cloned(),
        cover_choices,
        hero_choices,
        logo_choices,
        icon_choices,
    })
}

// ── IGDB Metadata Fetcher ─────────────────────────────────────────────────────

static IGDB_ACCESS_TOKEN: Mutex<Option<(String, String, u64)>> = Mutex::new(None); // (profile_id, token, expiry_ms)

async fn get_igdb_access_token() -> Result<String, String> {
    let profile_id = vault::current_profile_id();
    let client_id =
        get_api_key("igdb_client_id".to_string()).ok_or("IGDB Client ID not configured")?;
    let client_secret =
        get_api_key("igdb_client_secret".to_string()).ok_or("IGDB Client Secret not configured")?;

    // Check if we have a valid cached token
    {
        let guard = IGDB_ACCESS_TOKEN.lock().unwrap();
        if let Some((cached_profile_id, token, expiry)) = guard.as_ref() {
            if cached_profile_id == &profile_id && now_ms() < *expiry {
                return Ok(token.clone());
            }
        }
    }

    // Request new token
    let params = [
        ("client_id", client_id.as_str()),
        ("client_secret", client_secret.as_str()),
        ("grant_type", "client_credentials"),
    ];

    let resp = http()
        .post("https://id.twitch.tv/oauth2/token")
        .form(&params)
        .send()
        .await
        .map_err(|e| format!("IGDB token request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("IGDB token request HTTP {}", resp.status()));
    }

    #[derive(Deserialize)]
    struct TokenResponse {
        access_token: String,
        expires_in: u64,
    }

    let token_resp: TokenResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse IGDB token response: {}", e))?;

    let expiry_ms = now_ms() + (token_resp.expires_in * 1000) - 60000; // 1 minute buffer

    // Cache the token
    {
        let mut guard = IGDB_ACCESS_TOKEN.lock().unwrap();
        *guard = Some((profile_id, token_resp.access_token.clone(), expiry_ms));
    }

    Ok(token_resp.access_token)
}

#[tauri::command]
pub async fn fetch_igdb_metadata(url: String) -> Result<GameMetadata, String> {
    let token = get_igdb_access_token().await?;

    // Extract game ID from URL (e.g., https://www.igdb.com/games/counter-strike)
    let game_id = url.split('/').next_back().ok_or("Invalid IGDB URL")?;

    // GraphQL query for game details
    let query = format!(
        r#"
        fields name, summary, cover.url, screenshots.url, genres.name, involved_companies.company.name,
               involved_companies.developer, involved_companies.publisher, release_dates.date,
               rating, rating_count, platforms.name, websites.url,
               version_parent.name, version_parent.slug, version_parent.url,
               parent_game.name, parent_game.slug, parent_game.url,
               collections.name, collections.slug, collections.url,
               franchise.name, franchise.slug, franchise.url,
               franchises.name, franchises.slug, franchises.url,
               dlcs.name, dlcs.slug, dlcs.url,
               expanded_games.name, expanded_games.slug, expanded_games.url,
               expansions.name, expansions.slug, expansions.url,
               forks.name, forks.slug, forks.url,
               ports.name, ports.slug, ports.url,
               remakes.name, remakes.slug, remakes.url,
               remasters.name, remasters.slug, remasters.url,
               similar_games.name, similar_games.slug, similar_games.url,
               standalone_expansions.name, standalone_expansions.slug, standalone_expansions.url;
        where slug = "{}";
        limit 1;
    "#,
        game_id
    );

    let resp = http()
        .post("https://api.igdb.com/v4/games")
        .header("Authorization", format!("Bearer {}", token))
        .header(
            "Client-ID",
            get_api_key("igdb_client_id".to_string()).unwrap_or_default(),
        )
        .body(query)
        .send()
        .await
        .map_err(|e| format!("IGDB API request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("IGDB API HTTP {}", resp.status()));
    }

    #[derive(Deserialize)]
    struct IgdbGame {
        name: Option<String>,
        summary: Option<String>,
        cover: Option<IgdbCover>,
        screenshots: Option<Vec<IgdbScreenshot>>,
        genres: Option<Vec<IgdbGenre>>,
        involved_companies: Option<Vec<IgdbCompany>>,
        release_dates: Option<Vec<IgdbReleaseDate>>,
        rating: Option<f64>,
        #[allow(dead_code)]
        rating_count: Option<u64>,
        platforms: Option<Vec<IgdbPlatform>>,
        #[allow(dead_code)]
        websites: Option<Vec<IgdbWebsite>>,
        parent_game: Option<IgdbNamedResource>,
        version_parent: Option<IgdbVersionParent>,
        collections: Option<Vec<IgdbNamedResource>>,
        franchise: Option<IgdbNamedResource>,
        franchises: Option<Vec<IgdbNamedResource>>,
        dlcs: Option<Vec<IgdbNamedResource>>,
        expanded_games: Option<Vec<IgdbNamedResource>>,
        expansions: Option<Vec<IgdbNamedResource>>,
        forks: Option<Vec<IgdbNamedResource>>,
        ports: Option<Vec<IgdbNamedResource>>,
        remakes: Option<Vec<IgdbNamedResource>>,
        remasters: Option<Vec<IgdbNamedResource>>,
        similar_games: Option<Vec<IgdbNamedResource>>,
        standalone_expansions: Option<Vec<IgdbNamedResource>>,
    }

    #[derive(Deserialize)]
    struct IgdbCover {
        url: Option<String>,
    }

    #[derive(Deserialize)]
    struct IgdbScreenshot {
        url: Option<String>,
    }

    #[derive(Deserialize)]
    struct IgdbGenre {
        name: Option<String>,
    }

    #[derive(Deserialize)]
    struct IgdbCompany {
        company: Option<IgdbCompanyDetail>,
        developer: Option<bool>,
        publisher: Option<bool>,
    }

    #[derive(Deserialize)]
    struct IgdbCompanyDetail {
        name: Option<String>,
    }

    #[derive(Deserialize, Clone)]
    struct IgdbReleaseDate {
        date: Option<i64>,
    }

    #[derive(Deserialize)]
    struct IgdbPlatform {
        name: Option<String>,
    }

    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct IgdbWebsite {
        url: Option<String>,
    }

    #[derive(Deserialize, Clone)]
    struct IgdbNamedResource {
        name: Option<String>,
        slug: Option<String>,
        url: Option<String>,
    }

    type IgdbVersionParent = IgdbNamedResource;

    let games: Vec<IgdbGame> = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse IGDB response: {}", e))?;

    let game = games.first().ok_or("Game not found in IGDB")?;

    let cover_url = game.cover.as_ref().and_then(|c| c.url.as_ref()).map(|u| {
        if u.starts_with("//") {
            format!("https:{}", u)
        } else {
            u.clone()
        }
    });

    let screenshots: Vec<String> = game
        .screenshots
        .as_ref()
        .map(|s| {
            s.iter()
                .filter_map(|sc| sc.url.as_ref())
                .map(|u| {
                    if u.starts_with("//") {
                        format!("https:{}", u)
                    } else {
                        u.clone()
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let tags: Vec<String> = game
        .genres
        .as_ref()
        .map(|g| g.iter().filter_map(|genre| genre.name.clone()).collect())
        .unwrap_or_default();

    let mut developers: Vec<String> = Vec::new();
    let mut publishers: Vec<String> = Vec::new();
    if let Some(companies) = &game.involved_companies {
        for ic in companies {
            if let Some(company) = &ic.company {
                if let Some(name) = &company.name {
                    if ic.developer.unwrap_or(false) {
                        developers.push(name.clone());
                    }
                    if ic.publisher.unwrap_or(false) {
                        publishers.push(name.clone());
                    }
                }
            }
        }
    }

    let developer = if developers.is_empty() {
        None
    } else {
        Some(developers.join(", "))
    };
    let _publisher = if publishers.is_empty() {
        None
    } else {
        Some(publishers.join(", "))
    };

    let release_date = game
        .release_dates
        .as_ref()
        .and_then(|d| d.first().cloned())
        .and_then(|rd| rd.date)
        .map(|timestamp| {
            let dt = chrono::DateTime::from_timestamp(timestamp, 0).unwrap_or_default();
            dt.format("%Y-%m-%d").to_string()
        });

    let rating = game.rating.map(|r| (r / 10.0).to_string()); // Convert to 0-10 scale

    let os = game.platforms.as_ref().map(|p| {
        p.iter()
            .filter_map(|pl| pl.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    });

    let mut relations = Vec::new();
    let mut seen_relations = HashSet::new();
    let version_parent_url = game
        .version_parent
        .as_ref()
        .and_then(|value| igdb_game_url(value.slug.as_deref(), value.url.as_deref()));
    let parent_game_url = game
        .parent_game
        .as_ref()
        .and_then(|value| igdb_game_url(value.slug.as_deref(), value.url.as_deref()));
    let franchise_url = game
        .franchise
        .as_ref()
        .and_then(|value| igdb_game_url(value.slug.as_deref(), value.url.as_deref()));
    push_relation_entry(
        &mut relations,
        &mut seen_relations,
        "version",
        game.version_parent
            .as_ref()
            .and_then(|value| value.name.as_deref()),
        version_parent_url.as_deref(),
    );
    push_relation_entry(
        &mut relations,
        &mut seen_relations,
        "parent game",
        game.parent_game
            .as_ref()
            .and_then(|value| value.name.as_deref()),
        parent_game_url.as_deref(),
    );
    push_relation_entry(
        &mut relations,
        &mut seen_relations,
        "franchise",
        game.franchise
            .as_ref()
            .and_then(|value| value.name.as_deref()),
        franchise_url.as_deref(),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "collection",
        game.collections
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "franchise",
        game.franchises
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "dlc",
        game.dlcs
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "expanded game",
        game.expanded_games
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "expansion",
        game.expansions
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "fork",
        game.forks
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "port",
        game.ports
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "remake",
        game.remakes
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "remaster",
        game.remasters
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "similar",
        game.similar_games
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    push_relation_entries(
        &mut relations,
        &mut seen_relations,
        "standalone expansion",
        game.standalone_expansions
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|value| {
                let url = igdb_game_url(value.slug.as_deref(), value.url.as_deref());
                (value.name, url)
            }),
    );
    if relations.len() > 16 {
        relations.truncate(16);
    }

    let metadata = GameMetadata {
        source: "igdb".to_string(),
        source_label: Some("IGDB".to_string()),
        source_url: url.clone(),
        title: game.name.clone(),
        version: game.version_parent.as_ref().and_then(|vp| vp.name.clone()),
        developer,
        publisher: None,
        genres: tags.clone(),
        overview: game.summary.clone(),
        overview_html: game.summary.clone(),
        cover_url,
        screenshots,
        tags,
        relations,
        engine: None,
        os,
        language: None,
        censored: None,
        release_date,
        last_updated: None,
        rating,
        price: None,
        circle: None,
        series: None,
        author: None,
        illustration: None,
        voice_actor: None,
        music: None,
        age_rating: None,
        product_format: None,
        file_format: None,
        file_size: None,
    };

    finalize_scrape_result("igdb", "IGDB", &url, Ok(metadata))
}

// ── RAWG Metadata Fetcher ─────────────────────────────────────────────────────

#[tauri::command]
pub async fn fetch_rawg_metadata(url: String) -> Result<GameMetadata, String> {
    let api_key = load_api_keys()
        .rawg_api_key
        .ok_or("RAWG API key not configured")?;

    // Extract game slug from URL (e.g., https://rawg.io/games/counter-strike)
    let slug = url.split('/').next_back().ok_or("Invalid RAWG URL")?;

    let req_url = format!("https://api.rawg.io/api/games/{}?key={}", slug, api_key);

    let resp = http()
        .get(&req_url)
        .send()
        .await
        .map_err(|e| format!("RAWG API request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("RAWG API HTTP {}", resp.status()));
    }

    #[derive(Deserialize)]
    struct RawgGame {
        id: Option<i64>,
        name: Option<String>,
        slug: Option<String>,
        description_raw: Option<String>,
        background_image: Option<String>,
        background_image_additional: Option<String>,
        metacritic: Option<i32>,
        released: Option<String>,
        developers: Option<Vec<RawgDeveloper>>,
        publishers: Option<Vec<RawgPublisher>>,
        genres: Option<Vec<RawgGenre>>,
        #[allow(dead_code)]
        platforms: Option<Vec<RawgPlatform>>,
        #[allow(dead_code)]
        website: Option<String>,
        parent_platforms: Option<Vec<RawgParentPlatform>>,
        parents_count: Option<u64>,
        additions_count: Option<u64>,
        game_series_count: Option<u64>,
    }

    #[derive(Deserialize)]
    struct RawgDeveloper {
        name: Option<String>,
    }

    #[derive(Deserialize)]
    struct RawgPublisher {
        name: Option<String>,
    }

    #[derive(Deserialize)]
    struct RawgGenre {
        name: Option<String>,
    }

    #[derive(Deserialize)]
    struct RawgPlatform {
        #[allow(dead_code)]
        platform: Option<RawgPlatformDetail>,
    }

    #[derive(Deserialize)]
    struct RawgPlatformDetail {
        name: Option<String>,
    }

    #[derive(Deserialize)]
    struct RawgParentPlatform {
        platform: Option<RawgPlatformDetail>,
    }

    let game: RawgGame = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse RAWG response: {}", e))?;

    let screenshots: Vec<String> = vec![
        game.background_image.clone(),
        game.background_image_additional,
    ]
    .into_iter()
    .flatten()
    .collect();

    let tags: Vec<String> = game
        .genres
        .as_ref()
        .map(|g| g.iter().filter_map(|genre| genre.name.clone()).collect())
        .unwrap_or_default();

    let developer = game.developers.as_ref().map(|d| {
        d.iter()
            .filter_map(|dev| dev.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    });

    let _publisher = game.publishers.as_ref().map(|p| {
        p.iter()
            .filter_map(|pub_item| pub_item.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    });

    let os = game.parent_platforms.as_ref().map(|p| {
        p.iter()
            .filter_map(|pp| pp.platform.as_ref().and_then(|pl| pl.name.clone()))
            .collect::<Vec<_>>()
            .join(", ")
    });

    let rating = game.metacritic.map(|m| (m as f64 / 10.0).to_string());

    let relation_slug = game
        .slug
        .clone()
        .or_else(|| game.id.map(|id| id.to_string()));
    let mut relations = Vec::new();
    let mut seen_relations = HashSet::new();
    if let Some(slug) = relation_slug.as_deref() {
        if game.parents_count.unwrap_or(0) > 0 {
            push_relation_entries(
                &mut relations,
                &mut seen_relations,
                "parent game",
                fetch_rawg_relation_page(&api_key, slug, "parent-games", 6).await?,
            );
        }
        if game.additions_count.unwrap_or(0) > 0 {
            push_relation_entries(
                &mut relations,
                &mut seen_relations,
                "addition",
                fetch_rawg_relation_page(&api_key, slug, "additions", 6).await?,
            );
        }
        if game.game_series_count.unwrap_or(0) > 0 {
            push_relation_entries(
                &mut relations,
                &mut seen_relations,
                "series",
                fetch_rawg_relation_page(&api_key, slug, "game-series", 8).await?,
            );
        }
    }
    if relations.len() > 16 {
        relations.truncate(16);
    }

    let metadata = GameMetadata {
        source: "rawg".to_string(),
        source_label: Some("RAWG".to_string()),
        source_url: url.clone(),
        title: game.name.clone(),
        version: None,
        developer,
        publisher: None,
        genres: tags.clone(),
        overview: game.description_raw.clone(),
        overview_html: game.description_raw.clone(),
        cover_url: game.background_image,
        screenshots,
        tags,
        relations,
        engine: None,
        os,
        language: None,
        censored: None,
        release_date: game.released,
        last_updated: None,
        rating,
        price: None,
        circle: None,
        series: None,
        author: None,
        illustration: None,
        voice_actor: None,
        music: None,
        age_rating: None,
        product_format: None,
        file_format: None,
        file_size: None,
    };

    finalize_scrape_result("rawg", "RAWG", &url, Ok(metadata))
}

// ── MobyGames Metadata Fetcher ─────────────────────────────────────────────────

#[tauri::command]
pub async fn fetch_mobygames_metadata(url: String) -> Result<GameMetadata, String> {
    let api_key = load_api_keys()
        .mobygames_api_key
        .ok_or("MobyGames API key not configured")?;

    // Extract game ID from URL (e.g., https://www.mobygames.com/game/counter-strike)
    let parts: Vec<&str> = url.split('/').collect();
    let game_id = parts
        .iter()
        .position(|&p| p == "game")
        .and_then(|idx| parts.get(idx + 1))
        .ok_or("Invalid MobyGames URL")?;

    let req_url = format!(
        "https://api.mobygames.com/v1/games?api_key={}&id={}",
        api_key, game_id
    );

    let resp = http()
        .get(&req_url)
        .send()
        .await
        .map_err(|e| format!("MobyGames API request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("MobyGames API HTTP {}", resp.status()));
    }

    #[derive(Deserialize)]
    struct MobyResponse {
        games: Option<Vec<MobyGame>>,
    }

    #[derive(Deserialize, Clone)]
    struct MobyGame {
        title: Option<String>,
        description: Option<String>,
        #[allow(dead_code)]
        moby_url: Option<String>,
        sample_cover_image: Option<MobyImage>,
        genres: Option<Vec<MobyGenre>>,
        platforms: Option<Vec<MobyPlatform>>,
        developers: Option<Vec<MobyDeveloper>>,
        publishers: Option<Vec<MobyPublisher>>,
        release_date: Option<MobyReleaseDate>,
        critic_score: Option<f64>,
    }

    #[derive(Deserialize, Clone)]
    struct MobyImage {
        image: Option<String>,
    }

    #[derive(Deserialize, Clone)]
    struct MobyGenre {
        genre_name: Option<String>,
    }

    #[derive(Deserialize, Clone)]
    struct MobyPlatform {
        platform_name: Option<String>,
    }

    #[derive(Deserialize, Clone)]
    struct MobyDeveloper {
        developer_name: Option<String>,
    }

    #[derive(Deserialize, Clone)]
    struct MobyPublisher {
        publisher_name: Option<String>,
    }

    #[derive(Deserialize, Clone)]
    struct MobyReleaseDate {
        y: Option<u32>,
        m: Option<u32>,
        d: Option<u32>,
    }

    let moby_resp: MobyResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse MobyGames response: {}", e))?;

    let game = moby_resp
        .games
        .and_then(|g| g.first().cloned())
        .ok_or("Game not found in MobyGames")?;

    let cover_url = game
        .sample_cover_image
        .as_ref()
        .and_then(|i| i.image.clone());

    let tags: Vec<String> = game
        .genres
        .as_ref()
        .map(|g| {
            g.iter()
                .filter_map(|genre| genre.genre_name.clone())
                .collect()
        })
        .unwrap_or_default();

    let developer = game.developers.as_ref().map(|d| {
        d.iter()
            .filter_map(|dev| dev.developer_name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    });

    let publisher = game.publishers.as_ref().map(|p| {
        p.iter()
            .filter_map(|pub_item| pub_item.publisher_name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    });

    let os = game.platforms.as_ref().map(|p| {
        p.iter()
            .filter_map(|pl| pl.platform_name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    });

    let release_date = game.release_date.as_ref().and_then(|rd| {
        if let (Some(y), Some(m), Some(d)) = (rd.y, rd.m, rd.d) {
            Some(format!("{:04}-{:02}-{:02}", y, m, d))
        } else if let Some(_y) = rd.y {
            rd.y.map(|y| format!("{:04}", y))
        } else {
            None
        }
    });

    let rating = game.critic_score.map(|s| (s / 10.0).to_string());

    let metadata = GameMetadata {
        source: "mobygames".to_string(),
        source_label: Some("MobyGames".to_string()),
        source_url: url.clone(),
        title: game.title.clone(),
        version: None,
        developer,
        publisher,
        genres: tags.clone(),
        overview: game.description.clone(),
        overview_html: game.description.clone(),
        cover_url,
        screenshots: Vec::new(),
        tags,
        relations: Vec::new(),
        engine: None,
        os,
        language: None,
        censored: None,
        release_date,
        last_updated: None,
        rating,
        price: None,
        circle: None,
        series: None,
        author: None,
        illustration: None,
        voice_actor: None,
        music: None,
        age_rating: None,
        product_format: None,
        file_format: None,
        file_size: None,
    };

    finalize_scrape_result("mobygames", "MobyGames", &url, Ok(metadata))
}

#[cfg(test)]
mod f95_parser_tests {
    use super::*;

    const THREAD: &str = r##"<html><body>
<h1 class="p-title-value"><span class="p-title-prefix"><a href="/forums/games.2/?prefix_id=31" class="labelLink"><span class="label label--royalBlue">Unreal Engine</span></a><span class="label-append">&nbsp;</span></span><span class="label label--red">Completed</span> Seek In! [v1.0.4] [OKKSG]</h1>
<span class="js-tagList"><a href="/tags/3d-game/" class="tagItem">3d game</a><a href="/tags/sci-fi/" class="tagItem">sci-fi</a></span>
<a href="/tags/">Tags List</a>
<div class="message-body"><div class="bbWrapper">
<b>Release Date</b>: 2023-07-08<br>
<b>Developer</b>: OKKSG <div class="messageHide messageHide--link"><a href="/login/">Log in or register to see links</a></div><br>
<b>Censored</b>: Yes (Mosaics)<br>
<b>Version</b>: 1.0.4<br>
<a class="js-lbImage" href="//attachments.f95zone.to/2023/07/111_cover.jpg"><img src="data:image/gif;base64,R0lGOD" data-src="//attachments.f95zone.to/2023/07/111_cover.jpg" alt=""></a>
<a class="js-lbImage" href="/attachments/222/"><img src="/attachments/222/222.png" class="bbImage"></a>
<a class="js-lbImage" href="https://attachments.f95zone.to/2023/07/333.jpg"><img src="https://attachments.f95zone.to/2023/07/333_thumb.jpg" class="bbImage"></a>
<img class="bbImage" src="https://f95zone.to/styles/default/xenforo/widgets/logo.png">
</div></div></body></html>"##;

    fn post_html_of(doc: &Html) -> String {
        doc.select(&sel(".message-body .bbWrapper"))
            .next()
            .map(|el| el.inner_html())
            .unwrap_or_default()
    }

    #[test]
    fn title_ignores_engine_and_status_badges() {
        let doc = Html::parse_document(THREAD);
        assert_eq!(f95_title(&doc).as_deref(), Some("Seek In!"));
    }

    #[test]
    fn developer_stops_before_store_links() {
        assert_eq!(clean_developer("OKKSG DLsite - Ci-en"), "OKKSG");
        assert_eq!(
            clean_developer("Adeptus Steve Patreon - Twitter - Website"),
            "Adeptus Steve"
        );
        assert_eq!(clean_developer("OKKSG"), "OKKSG");
    }

    #[test]
    fn developer_ignores_guest_login_wall() {
        let doc = Html::parse_document(THREAD);
        let post = post_html_of(&doc);
        let developer = extract_field(&post, "Developer").map(|value| clean_developer(&value));
        assert_eq!(developer.as_deref(), Some("OKKSG"));
    }

    #[test]
    fn tags_come_from_thread_tag_list_only() {
        let doc = Html::parse_document(THREAD);
        let post = post_html_of(&doc);
        assert_eq!(f95_tags(&doc, &post), vec!["3d game", "sci-fi"]);
    }

    #[test]
    fn media_proxy_only_accepts_f95_hosts() {
        let encoded = urlencoding::encode("https://attachments.f95zone.to/2024/12/1.jpg");
        let uri = format!("http://libmaly-media.localhost/i?u={}", encoded);
        assert_eq!(
            media_target_from_uri(&uri).as_deref(),
            Some("https://attachments.f95zone.to/2024/12/1.jpg")
        );
        let foreign = format!(
            "http://libmaly-media.localhost/i?u={}",
            urlencoding::encode("https://example.com/a.jpg")
        );
        assert!(media_target_from_uri(&foreign).is_none());
    }

    #[test]
    fn thumbnail_paths_upgrade_to_full_size() {
        let html = r##"<div class="message-body"><div class="bbWrapper">
        <a class="js-lbImage" href="/attachments/5/"><img class="bbImage" src="data:image/svg+xml,x" data-src="https://attachments.f95zone.to/2024/12/thumb/5_ss-1.jpg"></a>
        </div></div>"##;
        let doc = Html::parse_document(html);
        let (cover, screenshots) = f95_media(&doc);
        assert_eq!(
            cover.as_deref(),
            Some("https://attachments.f95zone.to/2024/12/5_ss-1.jpg")
        );
        assert!(screenshots.is_empty());
    }

    #[test]
    fn media_urls_are_absolute_image_files() {
        let doc = Html::parse_document(THREAD);
        let (cover, screenshots) = f95_media(&doc);
        assert_eq!(
            cover.as_deref(),
            Some("https://attachments.f95zone.to/2023/07/111_cover.jpg")
        );
        assert_eq!(
            screenshots,
            vec![
                "https://f95zone.to/attachments/222/222.png",
                "https://attachments.f95zone.to/2023/07/333.jpg",
            ]
        );
    }
}
