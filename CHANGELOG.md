# Changelog

## 1.10.2 - 2026-11-28

### 🐛 Fixes
- **F95zone sign-in** — the site now guards its login form with a Cloudflare Turnstile challenge, so the background form POST was answered with its generic "Oops! We ran into some problems" page and every attempt ended as "Login failed - check credentials". Sign-in now opens the real form in a webview window: the challenge is solved there, and as soon as the `xf_user` cookie appears the whole f95zone session is copied into the cookie jar the scrapers use and persisted to the vault, so it survives restarts. `f95_is_logged_in` short-circuits on that stored session instead of hitting the homepage on every check, and the old `f95_login` command now reports the browser-check requirement explicitly instead of returning a silent `false`.
- **F95zone metadata fields** — the thread scraper read the whole `h1`, so the engine/status badges rendered as child elements leaked into the title (`Unreal Engine Completed Seek In!`); it now uses only the h1's text nodes. The developer field kept the store/social buttons that follow the name (`OKKSG DLsite - Ci-en`) and the guest-only "log in to see links" wall; both are trimmed, so the name alone is stored. Tags no longer pick up the site's `Tags List` link: only `a.tagItem` of the thread tag list (or the Genre spoiler) is used. Cover and screenshots are now built from the actual image files with absolute URLs — F95 serves protocol-relative/root-relative paths and `data:` placeholders, and lightbox links may point at attachment pages, which the webview rendered as broken images. The first image of the opening post is the cover again, and lightbox thumbnails are upgraded to their full-size file.
- **Window controls work** — the title-bar minimize, maximize and close buttons did nothing: the main window's capability only granted read-only window permissions, and the frontend call was rejected and swallowed by `.catch(() => {})`. The buttons now have `core:window:allow-minimize/maximize/unmaximize/close`, title-bar dragging gets `allow-start-dragging`, and closing the main window exits the launcher instead of hiding it in the tray.
- **F95zone covers and screenshots render again** — WebView2 rejects `attachments.f95zone.to` with `net::ERR_CERTIFICATE_TRANSPARENCY_REQUIRED` (the CDN certificate fails Certificate Transparency), even though the same URL loads in a browser. F95 images are now fetched by the Rust side over a small `libmaly-media` protocol and served from the app's own origin, so covers, screenshots and lightbox previews display again without re-fetching metadata.

## 1.10.1 - 2026-07-03
- New Stats "Goal-based play tracking"
- Update Linux dependency from libwebkit2gtk-4.1-devel to webkit2gtk4.1-devel
- Update cargo and bun packages

## 1.10.0 - 2026-05-10

### 🔌 Plugin System
- **JS metadata-source plugins** — third-party scripts can now act as full metadata sources by exporting a `fetchMetadata(url, html)` function; Libmaly pre-fetches the page and passes the HTML body to the function, which is evaluated via `boa_engine`, then maps the returned object to `GameMetadata`.
- **UI panel plugins** — plugins can bundle an `index.html` that is rendered in an `<iframe>` inside Settings → Plugins; panels can communicate with the host window via `postMessage`.
- **Install from ZIP** — plugins are distributed as standard ZIP archives containing `manifest.json` and the declared entrypoint; install via file picker.
- **Inline install** — metadata-source plugins can also be installed directly from a JS string (useful for scripting and testing).
- **Enable / disable / uninstall** — per-plugin toggle and permanent delete with full file cleanup.
- **Automatic source integration** — plugins are checked last in `resolve_metadata_source` / `fetch_metadata_for_url`; matched sources appear in the metadata source selector with a `plugin:` prefix.
- **Manifest schema** — `id`, `name`, `version`, `author`, `description`, `kind` (`metadata-source` | `ui-panel`), `urlPatterns` (regex list), `panelTitle`, `panelIcon`, `entrypoint`.

### 🏗️ Shared Frontend Core Extraction
- **`src/core/` barrel module** — platform-agnostic data and logic modules (`constants`, `game`, `helpers`, `layout`, `mediaPlaybackKnowledge`, `scanner`, `shaderCache`, `winetricksSupport`, `syncTypes`, `metadataUtils`, `gameAchievements`) extracted from `src/lib/` into a shared barrel importable by any future surface (mobile, web) without pulling in Tauri or layout code.
- **`src/lib/` narrowed** — now contains only Tauri-specific invoke wrappers and platform-specific adapters.

### 🌐 REST / WebSocket API Server
- **Local API server** — an optional HTTP + WebSocket server (axum 0.7, tower-http CORS) binds to `127.0.0.1:<port>` (default `39510`); loopback-only, not reachable from outside the machine.
- **Bearer token auth** — token is generated on first use and stored in the OS credential vault; visible and regeneratable in Settings → 🌐 API.
- **REST — Remote Control** — `GET /api/status`, `GET /api/library`, `GET /api/library/game?path=…`, `POST /api/launch`, `POST /api/kill`, `GET|POST /api/volume`.
- **REST — State Access** — `GET /api/metadata?path=…`, `GET /api/stats?path=…`, `GET /api/notes?path=…`.
- **REST — Extension Hooks** — `POST /api/notify` (push overlay notification), `POST /api/overlay/widget` (inject HTML widget), `DELETE /api/overlay/widget/:id`.
- **WebSocket** — `WS /ws` with query-param token auth; broadcasts `connected`, `game-started`, `game-finished`, `telemetry`, `library-updated`, `notification`, `overlay-widget-push`, `overlay-widget-remove`, `volume-requested` events.
- **Frontend event bridge** — `App.tsx` handles `api-launch-game`, `api-kill-game`, `api-push-notification`, `api-set-volume` Tauri events forwarded from the API server; `screenshotOverlay.tsx` handles `api-overlay-widget-push` / `api-overlay-widget-remove`.
- **Settings tab** — new **🌐 API** tab in Settings with enable toggle, port field, CORS origins field, apply & restart button, status badge, token show/hide/copy/regenerate, and an inline endpoint reference.
- **CORS** — configurable per-origin allowlist (default `http://localhost:*`), supports wildcard `*` for open access.

### 📦 SDK / Third-Party Developer Toolkit
- **`sdk/libmaly-sdk.ts`** — full TypeScript SDK client for Node.js ≥ 22 and modern browsers; optional `ws` npm package for older Node; zero mandatory dependencies.
- **REST wrappers** — typed methods for every API endpoint with `LibmalyApiError` on HTTP errors.
- **WebSocket client** — `connect()` / `disconnect()` / `on(event, handler)` / `off()` / `removeAllListeners()`, auto-reconnect with configurable delay, wildcard `"*"` handler for all events.
- **Examples** — 6 annotated Node.js scripts: status report, library table, fuzzy-launch, overlay notification, live session timer widget, event logger.
- **HTML dashboard** — zero-install single-file `sdk/examples/dashboard.html` — open in any browser, paste token, connect; shows live CPU/RAM bars, library with ▶ launch buttons, live event log, notification sender.
- **Developer documentation** — full API reference, WebSocket event catalogue, integration patterns (Discord Rich Presence, achievement tracker, CSV export, Discord webhook, CPU alert widget), error handling guide, and security notes in `sdk/DOCS.md`.
- **README** — added *Third-Party Integration* section linking to SDK, examples, and documentation.

### 📹 Instant Replay
- **Circular ring-buffer capture** — a Rust background thread (`libmaly-replay`) captures frames at ~5 FPS while a game is running, scaled to ≤ 640 × 360 px before storage, holding the last 150 frames (≈ 30 s).
- **GIF export** — always available via pure-Rust `image` crate; `gif` feature added to the existing `image` dependency.
- **MP4 export** — optional; invokes `ffmpeg` on PATH and falls back to GIF if unavailable.
- **F9 hotkey** — the existing Windows low-level keyboard hook now also intercepts F9 to immediately save a GIF replay to disk during an active session and emits a `replay-saved` event.
- **Tauri commands** — `save_instant_replay`, `get_replay_clips`, `delete_replay_clip`, `analyze_replay_highlights`, `save_highlight_clip`.
- **Auto-highlight detection** — `analyze_replay_highlights` samples every 16th pixel across consecutive frames to compute a mean-absolute-RGB difference score; peaks above a configurable threshold (default ≈ 0.08) are returned as up to 10 `HighlightCandidate` entries with a normalized score and human-readable reason (`"scene change"`, `"rapid motion"`, `"motion spike"`).
- **Save highlight clip** — `save_highlight_clip` encodes a clip from a specific buffer window defined by a centre timestamp plus configurable before/after margins.
- **Clip storage** — clips are saved to a `replays/` subfolder alongside per-game screenshots.
- **Session lifecycle** — capture automatically starts (and clears the previous-session buffer) on `launch_game`, tracks PID changes through child-process switches, and stops cleanly on game exit; the buffer is preserved after stop so a replay can still be saved immediately after the session ends.
- **Overlay integration** — the Captures tab in the in-game overlay shows a Save Replay button (GIF/MP4), existing clips, an Analyze Highlights button with scored candidate list, and per-candidate Save Clip actions.

### 📡 Social & Connectivity
- **Peer-to-Peer Activity "Pulse"** — local-network UDP broadcast plus optional encrypted relay so friends can see what you are playing without a central server; sessions are visible library-wide with live elapsed times.
- **Agnostic Social Backend** — user-configurable relay URL accepting any compliant implementation; official Libmaly Cloud relay and fan-made/self-hosted relays work identically without feature-gating.
- **Concurrent Social Providers** — multi-provider architecture merges Libmaly-Relay, Discord, and Steam peers into one feed without sources overriding each other; each peer carries full source badges and can be cross-linked manually.
- **Relay Feature Negotiation** — on connect the app queries `/features` and adapts the UI dynamically (e.g. hides the Chat entry if the relay does not advertise that capability).
- **Anonymized Global Trending** — optional opt-in aggregates local play-counts into anonymous weekly stats (`"Most played this week globally"`) sent to and fetched from the relay with no personal identity attached.
- **Portable Social Identity** — ED25519 keypair generated locally; display name, handle, tagline, avatar, and banner stored in `social_identity.json`; full export/import as an encrypted file so identity is portable across installs and relay-independent.
- **Multi-protocol social linking** — friend records can be linked across providers (Libmaly fingerprint ↔ Discord user ID ↔ Steam ID) with auto-suggested pairings; linked peers appear as a single entry in the unified feed.
- **Friend activity** — friends list with per-peer relay activity polling; shows currently playing game, session duration, and last-seen timestamp; stored locally in `friends.json`.
- **Encrypted P2P Chat** — X25519 ECDH key agreement (vault-backed private key) → SHA-256 KDF → ChaCha20-Poly1305 AEAD encryption; ED25519 signature over each message for authentication; relay-mediated inbox (`/pulse/{room}/chat/send` + `.../inbox/{fp}?since=…`); conversations stored per-fingerprint on disk; auto-poll every 30 s; full UI with conversation list, unread badges, send status, and contact management.
- **Decentralized sharing (Nostr/ActivityPub)** — publishes game reviews, ratings, and screenshots to decentralized social feeds: Nostr (secp256k1 keypair, BIP340 Schnorr signatures, NIP-01 `kind:1` notes, configurable WebSocket relays) and Mastodon/ActivityPub (Bearer token, optional screenshot attachment via `POST /api/v2/media`, configurable visibility); private keys stored in OS keychain; live post preview before publishing; per-relay result reporting.

### 🎮 Epic Games Store (EOS SDK)
- **Dynamic EOS SDK loading** — loads `EOSSDK-Win64-Shipping.dll` (Windows) / `libEOSSDK-Linux-Shipping.so` (Linux) / `libEOSSDK-Mac-Shipping.dylib` (macOS) at runtime via `libloading`; DLL is never statically linked.
- **Platform initialization** — `EOS_Initialize` + `EOS_Platform_Create` on first use with user-supplied Product ID, Sandbox ID, Deployment ID, and Client ID; background 100 ms tick thread drives async callbacks.
- **Epic Account authentication** — supports Persistent Auth (silent re-login from stored token), Account Portal (Epic-hosted browser login), and Exchange Code flows via `EOS_Auth_Login`.
- **Secure credential storage** — Client Secret stored in the OS keychain via `vault::set_secret`; never written to disk in plaintext.
- **Ownership check** — `eos_query_ownership` calls `EOS_Ecom_QueryOwnership` to batch-verify up to 400 EGS Catalog Item IDs at once; results reported as `owned: true/false` per ID.
- **Achievement definitions** — `eos_get_achievements` queries `EOS_Achievements_QueryDefinitions` then iterates `EOS_Achievements_CopyAchievementDefinitionV2ByIndex` to return display names, descriptions, icon URLs, and hidden flags for all achievements.
- **Settings modal** — dedicated **Epic Games Store** modal (Account / Ownership / Achievements / Settings tabs) accessible from Social Providers; settings saved to `eos_config.json`.
- **Social Providers card** — new EGS card in the Social Providers modal launches the modal via `libmaly:open-epic-store` custom event.
- **`.gitignore` hygiene** — `third_party/EOS-SDK/Samples/`, `SDK/Lib/`, `SDK/Tools/`, `ThirdPartyNotices/` excluded; runtime DLLs and C headers kept.

## 1.9.0 - 2026-04-27

### ✨ Sidebar & Update Controls
- **Global notes in sidebar** — added a dedicated global notes panel below the Surprise button, with persistent storage and a Settings toggle to show or hide the block.
- **Pause app update checks** — added a separate System setting to disable startup checks for new LIBMALY versions, plus a quick dismiss action for the sidebar update badge.

### 🎮 MUGEN Engine Compatibility
- **Auto-detection** — Libmaly now automatically detects MUGEN/Ikemen GO games by inspecting the executable name and characteristic data files (`system.def`, `select.def`, `mugen.cfg`) in the game directory.
- **Single-core CPU affinity** — a new per-game toggle forces the game process to run on CPU core 0 only, preventing the multi-core stability crashes common to MUGEN on modern Windows systems (Windows only).
- **Large Address Aware patching** — added a per-game action to read and toggle the PE `IMAGE_FILE_LARGE_ADDRESS_AWARE` flag on Windows executables, allowing 32-bit MUGEN builds to access a larger virtual address space on 64-bit systems.
- **Automatic LAA safety backup** — before changing the LAA flag, Libmaly now creates a one-time backup of the original executable as `*.exe.laa.bak` in the same folder.
- **dgVoodoo2 graphics wrapper** — added per-game actions to copy D3D8/D3D9/D3D11/DDraw compatibility DLLs from a local dgVoodoo2 installation into the game folder, and to remove them again, fixing graphical glitches on modern Windows.
- **MUGEN Compatibility section in Customise** — the customisation modal now shows a dedicated MUGEN section (auto-shown when a MUGEN game is detected) with controls for the CPU affinity toggle and the dgVoodoo2 folder path/apply/remove actions.

### 📊 Stats & Tracking
- **Session timeline explorer** — added a zoomable per-day/per-week timeline in Stats to inspect exactly when sessions happened and how long they lasted.
- **Tag / developer breakdowns** — added over-time charts for top genres, tags, engines, developers, and collections to analyze playtime distribution trends.

### 🎨 UI / UX
- **Quick side panel** — added an optional in-view side panel on the game detail page with Notes, Tracker, and Media tabs so users can edit notes/checklists and access screenshot actions without leaving the current screen.
- **Game detail layout presets** — added per-profile game-detail layout presets (`metadata-first`, `screenshots-first`, `notes-first`) to reorder the main detail-page sections based on user preference.
- **Theme Marketplace / Gallery** — added a trusted-relay theme catalog browser in Settings for loading and installing community JSON themes.
- **Custom theme background images** — custom themes can now define an optional background image with overlay, opacity, and blur controls (Discord-theme style wallpapers).
- **Action bar decluttering** — consolidated the game detail action bar into a **Content ▾** dropdown (Notes, Tracker, Maps, Guides — highlighted when any content data exists) and a **More ▾** dropdown (Re-link, Update, Backup Saves, Cloud Save Zip, Fix Video Playback, F95 Login), reducing visible buttons to a manageable set while keeping all actions accessible.

### �️ In-Game Overlay
- **Real overlay window** — replaced the invisible screenshot ghost window with a full transparent full-screen overlay that stays on top of borderless-windowed games.
- **Shift+Tab toggle** — Rust-side `WH_KEYBOARD_LL` hook detects Shift+Tab during active sessions and emits `libmaly://overlay-toggle`, sliding the panel open/closed without focus loss.
- **Passive / active mode** — in passive mode the window is cursor-passthrough and invisible; Shift+Tab switches to active mode, enabling mouse interaction with the right-side panel.
- **Session data panel** — on game launch, the overlay receives the game title, cover art, notes, achievement checklist, and session start time; a live session timer ticks every second.
- **Context-aware metadata** — the overlay header shows the current game version badge; if an update is available it turns amber and shows the new version string.
- **4-tab panel** — Notes (read-only), Goals (achievement checklist), Captures (session screenshot grid), Alerts (in-game notifications).
- **System Monitor widget** — compact floating CPU/RAM/GPU widget visible in the bottom-left corner during any active session (passive mode); uses a Rust background thread polling `sysinfo` (cross-platform) for CPU% and RAM, and Windows PDH `GPU Engine(*engtype_3D)\Utilization Percentage` counter for GPU utilization. Also shown as a telemetry row in the overlay panel footer with mini bar indicators.
- **Screenshot toasts** — F12 captures still show the thumbnail toast in passive mode without opening the panel.
- **Markdown Note Editor** — the Notes tab is now fully editable in-overlay: toggle between a rendered Markdown preview and a raw textarea, auto-save on blur, and sync changes back to the main library without Alt-Tabbing. Supports headings, bold/italic/inline-code, and ordered/unordered lists.
- **In-game Web Browser** — a new Browser tab in the overlay panel launches a floating `overlay-browser` WebviewWindow that stays on top of the game. Includes quick-link buttons for F95zone, DLsite, VNDB, Google, Wikipedia, and YouTube; a free-form URL/search input (auto-prefixes `https://`, falls back to Google search); and game-specific search shortcuts that pre-fill the current game's title. The browser window has an injected toolbar (Back, Forward, Refresh, URL bar, Close) with window-drag support — no OS title bar needed.

### 🛒 Launcher & Store Integrations
- **RetroArch / emulator launcher integration** — added configurable emulator profiles (path, args template, optional core path, extensions), ROM-target import from the Add menu, per-game emulator/ROM overrides in Customise, and launch-time token expansion (`{rom}`, `{core}`, `{dir}`, `{name}`) so ROM entries launch through emulator profiles instead of being treated as raw executables.
- **SteamGridDB artwork sync** — added SteamGridDB sync for alternate covers, heroes, logos, and icons to improve presentation of imported and non-store games.

### 🌐 Sources & Extensibility
- **Interactive game maps integration** — added per-game map links with a dedicated modal for attaching interactive map providers (Map Genie–style services, community sources, custom URLs), grouped by category, accessible from the game detail page and quick side panel.
- **Guide / wiki provider slots** — added per-game guide/resource links with configurable external providers (walkthroughs, wikis, patch notes, modding resources, community links) covering 13 built-in providers (GameFAQs, IGN, StrategyWiki, PCGamingWiki, Fandom, Nexus Mods, ModDB, GameBanana, Reddit, Steam Discussions, and more).
- **Metadata post-processing rules** — added user-configurable post-processing for merged metadata: reorder global source priority, set per-field source preferences (e.g. prefer VNDB for titles), and define text cleanup rules (regex replace, trim affixes, strip brackets, case transforms, exclude-by-pattern on tags/genres) applied after multi-source merging.

### 🛠️ Technical
- **Desktop UI modularisation milestone** — completed extraction of large App-level UI blocks (modals and shared UI hooks) into feature modules, reducing `App.tsx` orchestration pressure and improving maintainability.
- **Build output cleanup** — the recurring `500+ kB` warning message is no longer shown in the UI workflow/task status.

## 1.8.1 - 2026-04-25

### 🪟 Windows Shell Integration
- **Explorer quick-launch for `.exe`** — added an optional Windows Explorer context-menu action to launch executables through Libmaly even when the app is closed.
- **Settings-managed registration** — users can now register or remove the Explorer quick-launch entry directly from Settings without editing the registry manually.
- **Direct executable handoff** — Libmaly now accepts a dedicated CLI launch path for quick-launch requests and can start a selected `.exe` immediately, even if it is not already saved in the library.
- **Explorer install for `.zip`** — added an optional Windows Explorer context-menu action to install ZIP archives into a Libmaly library folder directly from the file manager.
- **ZIP install flow with library selection** — when a ZIP install is triggered, Libmaly can install straight into the only registered library folder or ask which library root to use if multiple folders are configured.
- **Post-install archive scan** — after extracting a ZIP archive, Libmaly now scans the installed folder for launchable executables and adds detected games to the library automatically.

## 1.8.0 - 2026-04-20

### 🛒 Launcher & Store Integrations
- **Expanded Steam import flow** — Steam import can now resolve owned libraries through the Steam Web API using a SteamID, vanity URL, or profile link, merge installed manifests with uninstalled owned titles, and keep placeholder entries that can later be upgraded into local installs.
- **Epic Games Store via Legendary** — added Legendary status/auth detection, owned-library import, launch support for installed Epic titles, and install actions for uninstalled Epic placeholders directly from Libmaly.
- **itch.io Butler integration** — added owned-library browsing, install/update actions, cave tracking, install-location support, and reuse of a stored itch.io API key from inside Libmaly.
- **EA App / Ubisoft Connect / Rockstar import** — added Windows protocol-store discovery from registry/local launcher metadata and preserved launcher protocol URIs so imported titles can still open through their native launcher.
- **GameJolt & Battle.net experimental import** — added best-effort manifest/registry detection for installed titles plus optional metadata enrichment from public store pages.
- **Cross-store ownership grouping** — multiple owned entries for the same game are now merged into a single library card with provider-aware grouping and cleaner sidebar/detail-page presentation.
- **Remote install flow** — added direct install triggers from the game detail page for supported launchers, including Steam, Epic, and Ubisoft Connect.

### ☁️ Sync, Cloud & Recovery
- **Google Drive and Dropbox sync** — added browser-based OAuth flows, token refresh support, provider configuration, and direct deep-link callback handling inside the app.
- **Production-ready S3 sync backend** — replaced the previous stub with real S3/object-storage upload, download, existence checks, and save-backup upload support.
- **Cloud auto-backup scheduling** — added periodic automatic library-state uploads for supported cloud providers plus manual “Run Backup Now” controls and background-job status reporting.
- **Save backup uploads** — game save backups can now be zipped and uploaded to the configured sync provider, with provider-specific remote save-backup paths.
- **Advanced conflict resolution** — sync now exposes previewable conflict details with local/remote/base values, manual resolution choices, and clearer conflict reporting in the UI.
- **Profile-scoped sync state** — sync config, base snapshots, and pending OAuth state are now stored per Libmaly profile instead of sharing one global state file.

### 🔐 Security & Account Storage
- **OAuth & API Vault** — added a centralized secure vault backed by the OS credential store for storefront cookies, metadata API keys, OAuth tokens, and sync secrets.
- **Profile-aware secret isolation** — vault entries are now namespaced by the active Libmaly profile so storefront sessions and sync credentials stay separated between profiles.
- **Legacy secret migration** — plaintext cookie files, API-key files, and sync secrets are migrated into the secure vault on first use, with legacy files retained only as migration fallback.
- **New Vault settings tab** — replaced the old API Keys screen with a profile-aware vault overview for storefront sessions, metadata APIs, itch.io access, and sync-secret status.

### ⚙️ Settings & UX Refresh
- **General settings redesign** — rebuilt the Settings modal into a wider dashboard-style workspace with a hero summary, grouped surfaces, clearer tab descriptions, and better separation between profile, account, appearance, system, sync, and maintenance controls.
- **Layout Presets Manager** — added built-in layout presets plus custom saved presets for view mode, sidebar width, and sidebar visibility toggles so users can switch between different library navigation setups quickly.
- **Expanded integrations workspace** — the Integrations tab now covers Steam playtime import, Steam owned-library import, Epic via Legendary, itch.io Butler, protocol-based launcher imports, and experimental exotic store bridges from one place.
- **Richer sync settings UX** — cloud sync now includes provider-specific setup guides, OAuth launch flows for Google Drive and Dropbox, manual conflict preview before resolution, and clearer auto-backup status reporting.
- **Custom metadata sources tab** — added import/export management for JSON-powered custom metadata templates directly from Settings, including enable/override state and installed-template summaries.

### 💾 Saves, Metadata & Detail View
- **Save transfer tool** — added a dedicated save-transfer modal that detects common save locations for engines like Unity, Unreal, Ren'Py, and RPG Maker, with optional backup before copy.
- **Cloud Save Zip action** — the game detail page can now create a save backup zip and immediately upload it to the configured cloud provider.
- **Richer metadata relations** — expanded IGDB and RAWG relation scraping and upgraded relation rendering in the detail page with labels and outbound links.
- **Provider-aware launch controls** — the detail page now supports “Launch via…” provider selection, launcher-specific open/install labels, and grouped ownership-aware actions.
- **Custom metadata templates** — added installable JSON scraper templates for unsupported storefronts/sites, with Rust-side extraction, optional JS hooks, and custom-source matching in the metadata pipeline.
- **Multi-source metadata aggregation** — metadata records can now retain source snapshots, merge fields across providers, expose source badges/links in the detail page, and show cleaner combined source summaries in exports and feeds.
- **Save transfer and recovery polish** — game pages now expose direct save-transfer actions alongside backup/export tools, making manual migration between installs or versions easier.

### 📸 Screenshots & Media Workflow
- **Screenshot Comparison Tool** — added a dual-pane comparison modal for in-game screenshots with left/right selection, swap, shared zoom, synchronized scrolling, difference overlay, and tag/time-gap summaries.
- **Gallery workflow upgrades** — screenshot lightbox and gallery header now expose direct compare actions so visual regressions or session-to-session differences can be inspected without leaving the current game page.

### 🛠️ Technical
- **Resilient Windows file reads** — Steam/library and launcher metadata reads now use shared-access/retry logic so imports are more reliable while external clients are running.
- **Expanded import surface in Settings** — the Integrations tab now exposes dedicated entry points for Epic, itch.io, protocol-store, and exotic-store import flows in addition to Steam/Lutris/Playnite/GOG.
- **Improved sync UI guidance** — added provider-specific setup guidance, auto-backup explanations, and clearer status messaging for OAuth-based cloud sync.

## 1.7.1 - 2026-04-13

### 🛡️ Critical Fixes
- **Dev/Prod data isolation** — fixed critical issue where development environment metadata could overwrite production data. Debug builds now use a separate data directory with `-dev` suffix (e.g., `libmaly-dev` on Windows) to completely isolate development and production environments.
- **Automatic pre-update backups** — added mandatory backup creation before any app update, protecting against data corruption even when users choose "install without deleting the application" in the installer. Backups are stored with the label "pre-update-backup" and can be restored from Settings.

### 🔍 Search & Metadata
- **Preferred metadata source selector** — added ability to set a preferred metadata source (F95zone, DLsite, VNDB, MangaGamer, Johren, FAKKU) that is used by default in the Link Game Metadata modal.
- **Preferred web search engine selector** — added ability to choose the web search engine (DuckDuckGo, Google, Bing, Brave) used for metadata lookups in Link Game Metadata. This allows users to switch search engines if one is not available or preferred.

## 1.7.0 - 2026-04-12

### 📊 Stats & Visuals
- **Activity Heatmaps** — GitHub-style 365-day play activity grid in the Stats view.
- **Year-in-Review generator** — Automated summary card of the year's gaming habits, favorite developers, and milestones.
- **Productivity Correlation** — Optional "Time well spent" vs "Binge" detection based on session length and frequency.
- **Advanced Backdrop FX** — Dynamic blur and glassmorphism levels based on the current game's cover art colors.

### 🎨 UI / UX
- **Custom CSS / User Styles** — added a new "🎨 Custom CSS" tab in Settings that allows power users to inject custom CSS overrides. Changes are applied immediately and persisted in localStorage.
- **Local-only "Ghost" mode** — added per-game or per-profile setting to disable all outbound metadata/update checks for high-privacy games.
- **Scrollable tab bar** — fixed Settings modal tab overflow by making the tab bar horizontally scrollable.
- **API Keys configuration** — added a "🔑 API Keys" tab in Settings for configuring third-party API credentials.
- **Enhanced Customize Game modal** — added new customization options:
  - **Custom tags** — add free-form tags for organization and filtering with inline editing and removal.
  - **Personal review** — write personal thoughts and notes about games, stored locally.
  - **Manual metadata overrides** — manually set developer, publisher, genres, release date, and description when scrapers don't work or for custom entries.

### 🌐 Sources & Extensibility
- **Third-party store integration** — added metadata providers for generic game databases to cover games not on F95/DLsite.
  - **IGDB (Internet Game Database)** — implemented metadata fetcher using Twitch OAuth authentication. Requires Client ID and Client Secret.
  - **RAWG.io** — implemented metadata fetcher using API key authentication.
  - **MobyGames** — implemented metadata fetcher using API key authentication.
  - **Filter support** — added IGDB, RAWG, and MobyGames as filter options in the game library.
  - **URL detection** — added helper functions to detect and handle IGDB, RAWG, and MobyGames URLs.

### ☁️ Sync & Backup
- **Provider-agnostic library sync** — implemented WebDAV, Nextcloud, and Git backends for state/save sync. S3 backend stubbed for future AWS SDK integration.
  - **WebDAV support** — full WebDAV provider with URL, username, password, and path configuration.
  - **Nextcloud support** — WebDAV-based Nextcloud provider with automatic URL path adjustment.
  - **Git support** — Git provider with repository URL, branch, and optional username/password credentials.
  - **Sync configuration** — integrated sync settings as a "🔄 Sync" tab in Settings modal.
  - **Conflict resolution** — added SyncConflictModal for resolving local/remote state conflicts.
- **Sync API layer** — created TypeScript API layer for frontend sync operations (configure, upload, download, check remote, resolve conflicts).

### 🛡️ Reliability & Recovery
- **Data consistency tests** — added a "🧪 Consistency Tests" tab in Settings that runs integration tests for scan, launch, crash, and recovery scenarios.
  - **Games list validation** — checks for duplicate paths and missing required fields.
  - **Metadata consistency** — verifies metadata matches games list, detects orphaned entries.
  - **Notes consistency** — verifies notes match games list, detects orphaned entries.
  - **Collections consistency** — validates collection game paths against games list.
  - **Storage keys validation** — checks for required storage keys.
  - **JSON validity** — validates all libmaly storage keys contain valid data.

### 📦 Package Management
- **Added .rpm build support** — Red Hat Package Manager packages for Linux distributions (Fedora, CentOS, RHEL)
- **Updated build scripts** — added dedicated commands for different package formats:
  - `npm run tauri:build:rpm` - Build RPM packages
  - `npm run tauri:build:appimage` - Build AppImage packages
  - `npm run tauri:build:linux` - Build Linux binaries
- **Added Linux dependencies** — specified required system packages for RPM builds

### 🏆 Achievement & Checklist Tracker
- **Integrated per-game task lists** — added support for custom achievements and checklists (text + completion status) per game.
- **Live progress tracking** — "Tracker" button on game cards now shows "completed / total" stats and a status dot for pending tasks.
- **Dedicated Task Modal** — new interface for adding, editing, and deleting checklist items with auto-save capability.
- **Deep Integration** — achievement data is fully supported in library profiles, snapshots, cloud sync, and the migration wizard.
- **Global Search Support** — checklist items are now indexed and searchable via the `Ctrl+K` command palette.

### 🍷 Wine / Proton Diagnostics & Fixes
- **Proactive Media Diagnostics** — introduced engine-aware heuristics for RPG Maker, Unity, Ren'Py, and more to estimate video playback risk.
- **Launch-time Protection** — added warnings before first launch if a game has high dependency on intro videos and the current prefix is missing required components.
- **Intro Video Status Bar** — game pages now show an "Intro video (Wine)" assessment with clickable access to recommended fixes.
- **Media Fix Preview (Dry-run)** — new modal shows exactly which winetricks commands will be run before applying fixes.
- **Post-Install Verification** — the app now verifies and displays a diff of fixed media components after a winetricks run.
- **Prefix Compatibility Presets** — added one-click quick presets for common issues including fonts, DirectShow, xact, and input quirks.
- **Improved Error Handling** — winetricks failures now combine stdout/stderr and provide human-readable hints for 404s, permissions, and network issues.
- **Extended Diagnostics Export** — included the `mediaPlaybackKnowledgeBase` and per-game risk assessment in support reports.

### ⚡ Performance & Caching
- **Database Vacuum/Optimize** — added a periodic maintenance task that prunes old in-memory logs, trims the file-ops journal, and automatically removes orphaned temp files from failed atomic writes.
- **Manual Storage Optimization** — users can now trigger a full vacuum from the Settings -> System panel to reclaim disk space and trim background overhead.
- **Shader pre-caching support** — detect, import, and export DXVK/Proton shader cache artifacts to reduce stutter during first-run gameplay.
- **Cache warmup hints** — game pages now indicate if a game benefits from shader cache prep and show the current cache status.

### 🛠️ Technical
- **Unified versioned state store** — migrated local storage from unstable browser `localStorage` to a unified, versioned JSON state store managed by the Rust backend.
- **State Schema Migrations** — added a robust migration engine for the state store with forward migration support, version tracking, and automatic `.bak` rollbacks on failure.
- **Unconditionally Unified Storage** — all library and settings data is now saved to the same consistent JSON structure regardless of "portable" mode, ensuring extreme reliability against WebView cache wipes.


## 1.6.0 - 2026-04-02

### 📊 Stats & Analytics Overhaul
- **Complete StatsView redesign** — replaced basic 4-block layout with a comprehensive analytics dashboard
- **12 new stat cards** across 3 rows: total playtime, most played, longest session, busiest day, total launches, avg session, games with notes, games rated, total games, custom tags, collections, and wishlist
- **Top 5 rankings** — progress bar visualizations for most-played games by time and by launch count
- **Completion status breakdown** — color-coded badges showing Playing/Completed/On Hold/Dropped distribution
- **Playtime & games by source** — bar charts breaking down library by F95/DLsite/VNDB/etc.
- **Activity streak tracker** — counts consecutive days with at least one gaming session
- **Favorite gaming time** — 24-hour histogram showing when you play most
- **Top developers by playtime** — ranked list of most-played studios/creators
- **Rating distribution** — histogram of your ratings across 5 buckets (0-20 to 81-100)
- **Monthly playtime trend** — sparkline chart showing activity over the last 6 months
- **Activity heatmap** — GitHub-style 365-day calendar heatmap of gaming activity
- **Category ratings radar** — radar chart showing average scores across Gameplay/Story/Soundtrack/Visuals/Characters/Performance
- **Session mood distribution** — progress bars for Hype/Chill/Chaos mood tags
- **Playtime donut chart** — ring chart showing time distribution by source platform

### 🌐 Internationalization
- **10 languages now supported** — added **German** (Deutsch) and **French** (Français) to the existing 8 languages
- **External language pack support** — users can now import custom JSON translations from settings without waiting for an app update

### 👤 Profiles & Personalization
- **Multiple library profiles** — separate profiles with isolated library/state/settings storage, designed for different PCs, users, or future synced identities
- **Tray profile switching** — active profile can now be changed directly from the tray menu without reopening settings
- **Custom profile identity fields** — profiles now support `displayName`, `handle`, `tagline`, `avatarUrl`, `bannerUrl`, and `accentColor`
- **Active profile badge** — the current profile is surfaced in the top bar for clearer context while switching libraries

### 🎮 Game Page & Launch
- **Per-game media fix button** — "Fix Video Playback" button on game detail page (Linux/macOS) that installs recommended winetricks verbs for the game's Wine/Proton prefix
- **Launch-time video playback warning** — warns before launching if the selected prefix has known media component issues
- **Smart button visibility** — media fix button only shown on non-Windows platforms

### 🔔 Notifications
- **Custom in-app notification layer** — themed toast notifications for session end, replacing/augmenting system notifications
- **Session end toasts** — shows game name and playtime in a styled in-app toast with dismiss button
- **System notification fallback** — OS notifications still sent if permission granted (optional)

### 💬 Discord Integration
- **Discord Social SDK integration** — added Windows-first Discord connection layer with runtime SDK loading and diagnostics
- **Rich Presence for games** — active games now show title, session state, and elapsed time in Discord
- **Idle launcher presence** — optional status while LIBMALY is open but no game is running
- **Join secret support** — optional Discord join secret for the active game with launch/open handling in LIBMALY
- **Cover art in Rich Presence** — game cover images from metadata/custom covers are now used as Discord large art when available
- **Connected Games bridge** — quick access to Discord Connected Games settings from inside LIBMALY
- **Discord diagnostics logging** — status changes, reconnects, and presence updates now appear in the app diagnostics log

### 📸 Screenshots
- **Screenshot overlay history** — quick recent-captures strip in the overlay window to confirm/save/tag the last few screenshots without leaving the game

### 🧭 Sidebar & Navigation
- **Minimal sidebar mode** — denser sidebar layout for users who want more room for the game list
- **Customizable sidebar sections** — users can now hide unused tabs and action buttons such as News, Stats, Wishlist, Surprise, Add, Settings, and Logs
- **Settings access fallback** — if the sidebar settings button is hidden, a compact settings button is shown in the top bar so access is never lost

### 🛠️ Technical
- **Code modularization** — split `App.tsx` (500KB+) into `lib/constants.ts` and `lib/helpers.ts` to eliminate Babel deoptimization warning
- **Extracted 30+ utility functions** — path helpers, color helpers, rating helpers, metadata helpers, and formatting functions moved to shared modules
- **Extracted all constants** — storage keys, job IDs, rating categories, collection colors, and default settings moved to `constants.ts`
- **Fixed TypeScript errors** — added proper type annotations for `RATING_CATEGORIES` and resolved implicit `any` types


## 1.5.4 - 2026-04-02

### Internationalization (i18n)
- 8 languages added:
    - **English** (US)
    - **Russian** (Русский)
    - **Japanese** (日本語)
    - **Chinese** (中文)
    - **Korean** (한국어)
    - **Taiwanese Chinese** (繁體中文) — Traditional characters
    - **Polish** (Polski)
    - **Ukrainian** (Українська)
- Added translations for **all UI sections** including settings, library, game details, modals, and loading screens.
- Added **"What's New?" modal** that shows the changelog on first launch after an update, accessible anytime from settings.

## 1.5.3 - 2026-04-01

### Themes and customization
- Significant expansion of the visual palette with **15 new theme presets**:
    - **Light Themes**: Citrus Sherbert, Retro Raincloud, Sunrise, LoFi Vibes, Desert Khaki.
    - **Dark Themes**: Chroma Glow, Forest, Midnight Blurple, Mars, Dusk, Retro Storm, Neon Nights, Strawberry Lemonade, Aurora, Blurple Twilight.
- Added **Custom Theme Constructor**: Users can now create their own "Personal Theme" by fine-tuning over 20 CSS variables directly from the settings, including backgrounds, panel colors, text shades, and border intensities.
- Added **Reset to Defaults** functionality for custom themes.

### UI and UX improvements
- Implemented **custom UI components** to replace native browser elements for a more premium look:
    - **Checkboxes**: New animated checkmark with thematic scaling and accent-color integration.
    - **Select Menus**: Redesigned dropdowns with a custom chevron icon and smoother hover/active states.
    - **Number & Color inputs**: Cleaned up number inputs by hiding native spin buttons and restyled the color picker swatch with a modern, rounded design.
- Added **Global Scrollbar Restyling**: System-wide scrollbars are now thinner, rounded, and non-intrusive, matching the active theme colors.

### Reliability and performance
- Improved **network stability** for metadata scrapers (DLsite, VNDB, F95):
    - Added explicit **connection and request timeouts** to prevent requests from hanging indefinitely on flaky networks.
    - Updated User-Agent strings for better compatibility with API providers.
    - Verified and optimized the scraping health diagnostic reporting.

## 1.5.2 - 2026-03-29

### UI and themes
- Added two new theme presets: **Cotton Candy** (light pastel theme with pink and purple tones) and **Ocean Deep** (dark theme with deep blue and cyan tones).

## 1.5.1 - 2026-03-29

### Bug fixes
- Fixed critical issue where PowerShell/cmd would open when launching any game after Steam library import.
- Added proper validation for Steam app IDs to prevent launching games with invalid or empty app ID values.
- Improved Steam launch condition check to ensure proper optional chaining and type validation before attempting to launch through Steam.
- Reinforced error handling on the Rust backend to reject empty Steam app IDs.

## 1.5.0 - 2026-03-27

Summary of the work completed across this implementation cycle.

### Metadata and diagnostics
- Added scraper health monitoring with per-source failure reasons, parser-failure streak tracking, and source-wide parser failure detection.
- Extended diagnostics export/UI with scraper health snapshots.
- Added structured integrity and snapshot-restore reports for UI rendering and JSON export.
- Added `resolve_sync_conflicts` backend command for local/remote/base snapshot resolution.

### Reliability and recovery
- Added library integrity check with structured issue reporting.
- Added permissions diagnostics with actionable explanations for common write/access failures.
- Added state snapshots before risky operations and a manual `create_snapshot` command.
- Added snapshot listing, restore support, preview support, and a one-click restore wizard.
- Added crash-safe writes using atomic temp-and-rename flow plus recent file-ops journal.
- Added auto-recovery mode after crash with deferred background work and safe startup prompt.
- Hardened game process lifecycle handling with better start/exit detection, descendant PID tracking, and orphan cleanup attempts.
- Added auto-heal paths for moved/renamed game folders using confident remap suggestions.

### Background jobs and sync foundations
- Added unified background job status model: `queued`, `running`, `retrying`, `failed`, `permanent_failed`.
- Added queue execution with retry, exponential backoff, and concurrency limits.
- Moved metadata/update flows and folder sync flows onto the shared queue orchestration layer.

### Backup and retention
- Added save-file backup support.
- Added backup retention policy for snapshots and save backups with daily/weekly/monthly pruning.

### Import and interop
- Added Steam playtime import improvements and imported Steam library support from Steam manifests.
- Added Steam launch bridge for imported Steam titles with best-effort playtime sync back into LIBMALY.
- Added Lutris import with per-game runner/prefix overrides.
- Added Playnite and GOG Galaxy import flows.

### Wine / Proton
- Added prefix-level Wine/Proton media diagnostics for common video playback issues.
- Added one-click media compatibility fixes via recommended helper verbs.

### Screenshots and notifications
- Added custom screenshot toasts in the app UI.
- Added Windows-first screenshot overlay window shown over games, with thumbnail confirmation after capture.
- Disabled the browser/webview default context menu while preserving the custom sidebar menu and editable-field exceptions.

### UI and UX
- Fixed sidebar folder rendering to use a more reliable hierarchical tree instead of unstable pseudo-grouping.
- Added a setting so `Surprise me` can open a random game without launching it immediately.
- Fixed custom window controls so minimize/maximize/close react to clicks correctly.
- Added additional built-in theme presets: Mint Apple, Hanami, Dawn, Sunset, Crimson Moon, and Sepia.

### Roadmap and project hygiene
- Updated `TODO.md` to reflect completed reliability, sync, screenshot, import, and internal-interface work from this cycle.
- Bumped application version from `1.4.0` to `1.5.0`.
