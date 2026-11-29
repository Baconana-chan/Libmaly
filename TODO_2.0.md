# 🚀 Libmaly 2.0 — GPUI Migration TODO

Desktop Tauri roadmap: [TODO.md](TODO.md) · Mobile: [TODO_MOBILE.md](TODO_MOBILE.md)

This backlog tracks Libmaly **2.0**: a native Rust rewrite on **GPUI** (Zed's UI framework, consumed through `gpui-kit` and `gpui-rsx`), replacing the Tauri 2 + Preact/TypeScript frontend. The Rust backend is not discarded — ~28k lines of domain logic move into a UI-agnostic `libmaly-core` crate so the 1.x app and the 2.0 shell can share it during the transition.

Status: **Phase 0 complete** — `spike/gpui-spike` proves the visual port on raw `gpui 0.2.2`, `spike/gpui-kit-probe` proves the component kit, markdown, virtualization and OS integration on `gpui-kit` (results below). 1.x stays the shipping line until the parity gates at the bottom are met.

Progress board: [PORT_MAP.md](PORT_MAP.md) — every file to port, with line-weighted percentages.

Why this exists:

- Cold start is gated in two places that a native UI removes entirely: `main.tsx` renders nothing until `get_storage_bootstrap` returns a ~900 KB JSON blob, and `App.tsx` keeps the whole UI behind "Building your library…" until `runIncrementalSyncAll()` finishes a full `WalkDir` pass over every library folder. GPUI drops the webview, the 1.2 MB JS bundle and the IPC hop from that path.
- The always-on-top in-game overlay **does not currently work** in the Tauri build, so it is being rebuilt from scratch as a native window instead of patched further. Same reasoning applies to any part of the current UI that only survives through workarounds.
- The design is portable: 2735 `className=` usages are plain Tailwind utilities over 508 CSS custom properties, with only 47 custom selectors (25 of them `settings-*`). GPUI's `Styled` trait is deliberately Tailwind-shaped (`flex().items_center().gap_2().px_3()`), `.hover()/.active()/.focus()`/`.group_hover()` cover the state styles, and 27 themes reduce to one `Theme` token struct with runtime switching.

---

## 📏 Measured Baseline (1.10.x)

Keep these in sync when the numbers change — they are the arguments, not decoration.

| Area | Today |
| --- | --- |
| Rust backend | 28 291 lines, 23 files, **241** `#[tauri::command]` (lib.rs 102, metadata 24, p2p_chat 12, social_providers 11, eos 10, pulse 10, …) |
| Frontend | 44 589 lines TS/TSX; `App.tsx` 7 217, `SettingsModal` 5 134, `StatsView` 2 332, `GameDetail` 1 998, 39 modals + 3 views |
| Styling | 1180 lines CSS / 40 KB, 59 token blocks, 508 `--color-*`, 47 custom selectors, 2735 `className=`, **2705 inline `style={{…}}`**, 220 hex literals |
| Bundle | one 1.2 MB `main` chunk, no code splitting; i18n is a single 281 KB file with 10 languages |
| State | `state.json` 760–890 KB, read + parsed twice (Rust → IPC → JS) before first paint |
| Startup | reported 8–10 s to usable UI |

---

## 🎯 Goals & Non-Goals

### Goals

- [ ] **Native cold start** — process → first frame under 150 ms, usable library under 300 ms, warm start under 100 ms.
- [ ] **Visual parity** — the current look survives: same colours, spacing, density, 27 built-in themes, custom theme constructor, theme marketplace format.
- [ ] **Overlay that actually works** — native always-on-top surface with hit-testing, per-game layout, tested against real games on Windows.
- [ ] **One long-lived state owner** — SQLite instead of a monolithic JSON blob; no whole-library payloads travelling over IPC.
- [ ] **Zero feature loss on the desktop core** — library, metadata, stats, screenshots, sync, social, saves, launcher.

### Non-Goals

- [ ] **No mobile work here** — stays in [TODO_MOBILE.md](TODO_MOBILE.md).
- [ ] **No new features during the rewrite** — parity first; anything new lands on the 1.x branch or waits for 2.1.
- [ ] **No new plugin capabilities** — only parity or an explicit, documented break.
- [ ] **No macOS/Linux parity promises until Windows is done** — `gpui-kit` supports all three, but capture, overlay and process monitoring are Windows-first today.

---

## 🧭 Guiding Decisions

- [x] **Build on `gpui-kit`, not raw `gpui`** — `gpui-component` already ships Dialog, Input, Textarea, Editor, Table/DataTable with virtualization, charts, dock and notifications. Re-implementing 39 modals from primitives would dominate the schedule. Confirmed by the probe; note that the kit now brings its own `gpui-pre 0.3.14` fork, pinned exactly, so `gpui 0.2.2` is not the base.
- [ ] **Use `gpui-rsx` selectively** — convert markup-heavy leaves with `rsx! { <div class="flex …"> }`; keep plain Rust builders for stateful shells where the macro fights the borrow checker. Do not attempt a wholesale automated conversion of `App.tsx`.
- [ ] **Tokens, not classes** — `:root` and the 59 theme blocks become one `Theme` struct (`bg`, `panel`, `border`, `text_muted`, `accent`, …). Themes stay data; the custom theme constructor becomes a form over the same struct; `theme-marketplace.template.json` keeps working as an import format.
- [ ] **No HTML in the UI tree** — markdown through `pulldown-cmark` into `StyledText`; HTML sanitation disappears with the HTML renderer (still sanitise before storing network text).
- [ ] **Plugin panels need an explicit decision** — see Phase 9. `ui-panel` plugins are HTML in an `<iframe>` today, which GPUI cannot host.
- [x] **Webviews live in their own windows** — `gpui-webview 0.11` (on the `lb-wry` fork the kit pins) embeds WebView2 as a child HWND; under `gpui-pre` it paints **over** GPUI content in its bounds, cannot be clipped by a container, and the `gpui-fast` composition path that fixes this exists on macOS/Linux only. So: no `webview2-com` visual hosting, and no webviews inside the main window. Sign-ins (F95/DLsite/Fakku), store pages and plugin panels open a separate window, cookies are read with `WebView::cookies()` and imported into the reqwest jar — the same flow as the 1.10.2 F95zone fix.
- [ ] **Overlay is native** — separate window (or separate process) with its own render loop, not a webview, not a transparent HTML page.
- [ ] **`libmaly-core` has no UI, no Tauri, no GPUI** — pure domain + storage + network, so both shells compile against it.
- [ ] **Data stays portable** — until 2.0 is stable, import/export between `state.json` and SQLite must work in both directions.
- [x] **Compact header is the reference** — 2.0 ports the shipped compact header (badge, title, version, action row) as the `GameDetail` default. The 240 px hero from current source becomes an opt-in artwork mode, shown only for games with a real cover or custom background. Reasons: it matches what users run today, keeps Overview/Screenshots above the fold, and keeps image decoding off the first-frame path.

---

## 📐 Target Architecture

```text
libmaly-core        domain: scanner, state store (SQLite), metadata, stats,
                    collections, sync schema, vault, save transfer — no UI/platform deps
libmaly-platform    Windows/Linux/macOS glue: tray, global hotkeys, autostart,
                    single instance, deep links, notifications, process launch,
                    screen capture, overlay hooks
libmaly-ui          GPUI views, Theme, i18n, navigation, virtualized lists
libmaly-overlay     native in-game overlay window (own entry point)
libmaly-app         binary wiring: opens window, spawns services, owns app state
```

Dependency rule: `ui → core`, `platform → core`, `app → ui + platform + core`. `core` depends on neither `ui` nor `platform`.

---

## 🧪 Phase 0 — Spike & Decision Gates (2–3 weeks)

- [x] **Port one real screen** — `GameDetail` hero, action bar and two content cards ported to `spike/gpui-spike` with the real `App.css` tokens (cover image and backdrop blur still stubbed).
- [x] **Measure conversion throughput (ratio, not a stopwatch)** — 1 083 Rust lines replaced 773 `App.tsx` lines (sidebar/topbar) plus ~560 `GameDetail` lines, i.e. 0.8–1.0 Rust lines per TSX line. The 2 705 inline `style` objects were not measured separately — the port moved them into the same builder calls, with no extra line per style key. Per-day throughput is an estimate, see the decision gate.
- [x] **Validate `gpui-rsx` on three shapes** — virtualized-list row, dialog body and form block converted; all three compile and render. Results below.
- [x] **Validate `gpui-kit` coverage** — Dialog, DataTable (5 000 rows), VirtualList, Input, Textarea, Checkbox, Switch, Button, markdown tested on screen. Gap list below.
- [x] **Prove the theme path** — `Theme` built from `:root` with sparse `light`/`oled` overrides; runtime switching verified by clicking through all three. Custom theme constructor still to do.
- [x] **Prove markdown notes** — `gpui_base::text::markdown` renders headings, bold/italic, task checkboxes, fenced code with a language label, tables and blockquotes; links are styled as links. Selection/copy not exercised.
- [x] **Prove images** — `img(path)` reads files straight from disk (`Resource::Path` → `fs::read`), no asset source needed. Letterboxing inside a fixed-height box only worked once the element got an explicit `w`/`h`; `ObjectFit::Contain` alone stretched it. NSFW blur still open.
- [x] **Prove OS integration** — tray icon created, `Ctrl+Alt+F10` registered, child process launched and its session timed to 5.1 s through the child handle. Key delivery and pid-based monitoring of externally launched games are still open.
- [x] **Pin versions and commit the lockfile** — `gpui = "0.2.2"` pinned with `spike/gpui-spike/Cargo.lock`; the probe pins `gpui-pre = "=0.3.14"`, `gpui-kit = "0.11.0"`, `gpui-rsx = "0.13.0"` in `spike/gpui-kit-probe/Cargo.lock`.
- [x] **Decision gate** — continue, and make `gpui-kit` + its `gpui-pre` fork the base instead of raw `gpui 0.2.2`. Reasons below.

### Exit criteria

A side-by-side screenshot of one real screen that is visually indistinguishable from 1.x, plus a measured estimate of remaining UI work with a stated error margin.

### Spike results (measured 2026-11-27)

`spike/gpui-spike` — standalone crate, `gpui = "0.2.2"`, MSVC toolchain, no Tauri dependencies, no webview.

| Metric | Value |
| --- | --- |
| Cold `cargo build` (708 crates resolved, incl. deps) | 2 m 39 s |
| Incremental build after an edit | 11 s |
| Debug binary | 25 MB |
| Window | 1196×859, opens in well under 1 s, empty log |
| Working set at rest | 45.9 MB |
| Ported slice | `GameDetail` hero + action bar + two content cards |
| Rust lines for the slice | 689 (500 view + 189 theme) |
| TSX reference for the same slice | ~114 lines (hero + action bar) |
| Themes | 3 of 27 (`dark`, `light`, `oled`), sparse overrides, runtime switch verified |

Verified on screen: layout, gradients, borders, badges, hover state, click → theme switch, and light-theme token inheritance (`--color-accent` and the play/stop colours stay from `:root`, exactly like the CSS).

Second iteration, at the reference width: the body mirrors the real composition — `px-8 py-5` scroll area, `max-w-5xl` row, left column `gap-5` with Overview and Screenshots (contained image + 78×50 thumbnails), right rail `w-60` with Your Stats + 7-day play chart, Completion Status and Overall Rating.

Third iteration adds the `App.tsx` shell: 32 px topbar (`bg-panel`, `border-b border-soft`) with back/forward, the profile chip (letter avatar, `rounded-full`), `Library / <game>` breadcrumbs and the theme switch; 256 px sidebar (`bg-panel-2`, `border-r bg-deep`) with the LIBMALY / Новости / Статистика nav rows (`px-4 py-3`, 22 px icon, 14 px bold label, active row on `bg`), search field, collapsed filters, sort row with view toggles, COLLECTIONS / ПО РАЗРАБОТЧИКУ headers, wishlist row, the game list with letter chips and selection, and the Случайная игра / Заметки / Добавить block above Настройки / Логи. Capture: `screenshot-shell.png` (1600×877).

The screenshot width is no longer hardcoded: the PNG header is parsed at startup (width/height at bytes 16..24 of the file) and the box is fitted with `min(max_w/iw, max_h/ih)`, so `1392×752` gives `444×240` in the column and a `92.6×50` source cropped to `78×50` for thumbnails.

Fourth iteration makes that strip the real window titlebar, as in 1.x: `titlebar: None` gives a frameless window on Windows, the middle of the strip is a drag region via `window.start_window_move()`, and minimize / maximize / close are wired to `minimize_window()`, `zoom_window()` and `remove_window()`. Capture: `screenshot-titlebar.png` (1600×846, no OS titlebar).

Remaining visual deltas against 1.x at the same width: no `letter-spacing` (`tracking-widest`) equivalent, so section labels are tighter; icons are glyph stand-ins instead of the SVG set; the sidebar list is static (no virtualization or drag-resize yet); the frameless window has no taskbar title and no Aero-snap hints yet.

API findings to carry into the port:

- `linear_gradient` takes `linear_color_stop(color, percentage)`, not raw colours, and only two stops.
- No `font_bold`/`font_semibold` shorthand in 0.2.2 — use `font_weight(FontWeight::BOLD)`.
- A window title needs `WindowOptions { titlebar: Some(TitlebarOptions { title: … }) }`.
- No `transparent_black()` helper; use `hsla(0., 0., 0., 0.)`.
- Missing vs CSS: `backdrop-filter` (approximated with a solid tint), `text-shadow`.
- The hero's white title relies on the cover's darkening filter; without the image, light themes lose contrast. The cover pipeline is therefore not optional.

Still open in Phase 0: the drift check that ports the existing 1 272-line spike onto `gpui-pre`, and the image/NSFW work that belongs to the cover pipeline.

### `gpui-kit` probe (measured 2026-11-28)

`spike/gpui-kit-probe` — a second standalone crate (602 lines) on `gpui-kit = "0.11.0"`, `gpui-pre = "=0.3.14"`, `gpui-rsx = "0.13.0"`, `tray-icon = "0.27.0"`, `global-hotkey = "0.10.0"`.

**The blocking discovery:** `gpui-kit` has not built on crates.io `gpui` since 0.6. It vendors Zed's gpui snapshot as `gpui-pre` 0.3.14 and layers `gpui-base` / `gpui-component` / `gpui-kit-assets` on top. Mixing kit components into a `gpui 0.2.2` binary is impossible — two incompatible gpui type trees. So the base is either raw `gpui 0.2.2` with hand-written components, or the kit with its fork.

| Metric | Value |
| --- | --- |
| Crates in lock | 850 (spike: 708) |
| Cold build | ≥ 5 min (hit the 295 s command cap; finished in the background) |
| Incremental build | 18–20 s (spike: 11–13 s) |
| Debug binary | 53.3 MB (spike: 25 MB) |
| First render | 1.32 s warm, 2.82 s on the first run after boot (debug) |
| Working set | 57–60 MB (spike: 45.9 MB) |
| Virtual list, 5 000 rows | renders only visible rows; 17% of one core idle on that tab in debug |
| Same build on the form tab | 1.2% of one core idle |

Coverage against 1.x (probed on screen, not just in the docs):

| 1.x need | `gpui-kit` |
| --- | --- |
| 39 modals, confirmations | `Dialog`, `AlertDialog`, `Sheet`, `WindowExt::open_dialog` (stacked layers, focus trap) ✅ |
| `SettingsModal` (5 134 lines) | `Input`, `Textarea`, `NumberInput`, `Editor`, `OtpInput`, `Checkbox`, `Switch`, `Radio`, `Slider`, `Select`, `Combobox`, `ColorPicker`, `form` ✅ |
| Library list, tables, trees | `VirtualList` (5 000 rows verified), `Table`/`DataTable` (5 000 rows, sorting, resize, selection), `Tree`, `SearchableList` ✅ |
| `PlayChart`, `StatsView` | `chart`, `plot` ✅ |
| Game notes | `text::markdown` / `text::html` — headings, task lists, code fences, tables, quotes ✅ |
| Command palette | `command` ✅ |
| Toasts, menus, tooltips | `notification`, `alert`, `tooltip`, `popover`, `menu`, `native_menu` ✅ |
| Shell furniture | `dock`, `sidebar`, `title_bar`, `status_bar`, `tab`, `resizable`, `accordion`, `breadcrumb`, `stepper`, `progress`, `badge`, `kbd`, `avatar` ✅ |
| Screenshot annotation / comparison | ✗ no drawing surface — needs a custom `canvas` element or stays on 1.x |
| HTML plugin panels, store webviews | ✗ GPUI cannot host an `<iframe>`; same conclusion as the Phase 9 note |
| File dialog, drag & drop, window capture | ✗ not in the kit — `rfd`/`drop_target`/Windows capture to verify separately |
| Tray, global hotkey | ✗ not in the kit, but proven standalone on this probe |

`gpui-rsx` verdict: the macro is version-agnostic (it emits builder calls with a `::gpui` path, satisfied by a Cargo rename) and worked on all three checklist shapes — a card, a 5 000-row virtualized list row inside the `v_virtual_list` closure, and a dialog body with kit components embedded as `{expr}` children. Spacing classes are pixels by default (`gap-2` → 2 px, matching the tokens), arbitrary colours via `bg-[#eef2ff]`. It is not a wholesale replacement: component construction is an argument list (`<Button("save") label="Save" />`), and class strings must be literals to expand at compile time — stateful shells stay in builders, as planned.

OS integration, verified on screen: tray icon created (`TrayIconId("libmaly-probe")`), `Ctrl+Alt+F10` accepted by `RegisterHotKey`, a child process launched and its session measured at 5.1 s from `Child::try_wait`. Not exercised: actual hotkey delivery (needs a real key press), pid-based monitoring for games started outside our launcher, tray menu events.

### Decision gate (Phase 0 exit)

**Continue**, on `gpui-kit 0.11` + its `gpui-pre 0.3.14` fork — raw `gpui 0.2.2` is retired as the base.

- Coverage decides it: hand-writing Dialog, Input, Textarea, Table, Select and the form primitives for 39 modals is the single largest schedule risk in the plan, and the kit already has them.
- The fork is the same codebase one snapshot newer, so the drift check is a day of fixes (gradients, `font_weight`, `img`, list APIs), not a rewrite.
- Accepted costs: 850 crates instead of 708, a 53 MB debug binary, 1.3 s debug startup, and a third-party fork pinned exactly (`=0.3.14`) with deliberate upgrades.
- Narrowed scope: HTML plugin panels are out of the GPUI shell (separate webview window or 1.x only), and screenshot annotation needs a custom canvas.
- Remaining UI estimate: 42 696 TS lines × 0.8–1.0 observed ratio → 34 000–43 000 Rust lines; at the observed spike pace that is **10–16 weeks for two developers, ±40%**.
- Next actions: (1) port the 1 272-line spike to `gpui-pre` and record the drift, (2) start Phase 1 (`libmaly-core`) in parallel, since it is UI-independent.

---

## 🧱 Phase 1 — Extract `libmaly-core` (3–4 weeks)

- [ ] **Create the crate** and move the 23 backend modules into it, module by module, keeping 1.x green.
- [ ] **Separate logic from the 241 command wrappers** — `#[tauri::command]` functions become thin adapters over plain core functions.
- [ ] **Replace `AppHandle` + `emit`** in core with a typed event enum; the shell decides how to deliver it (Tauri event, GPUI `cx.emit`, log).
- [ ] **SQLite state store** — `rusqlite` is already a dependency: table-per-entity, per-profile scoping (`libmaly_profile::<id>::*` today), migrations with `schema_version`.
- [ ] **Bidirectional import** — `state.json` → SQLite and back, so a user can move between 1.x and 2.0 builds without losing data.
- [ ] **Kill whole-library IPC payloads** — `scan_games_incremental` currently receives `cachedGames` + `cachedMtimes` and returns the merged library; in core it reads and writes its own store.
- [ ] **Typed errors** — replace `Result<T, String>` at the core boundary; keep a `Display` conversion for UI messages.
- [ ] **Fixture tests** — scanning trees, metadata HTML snapshots, state import/export round-trip, sync schema compatibility.
- [ ] **Rewire 1.x to the crate** and ship it — this de-risks the whole migration independently of GPUI.

---

## 🪟 Phase 2 — GPUI Shell Foundation (2–3 weeks)

- [ ] **Window + lifecycle** — main window, minimize-to-tray, single instance, restore geometry.
- [ ] **App state as entities** — library, selection, settings, profiles; observers instead of the current prop-drilling in `App.tsx`.
- [ ] **Theme system** — token struct, 27 built-in themes, light/dark/OS-follow scheduling, seasonal accents, custom theme constructor, marketplace import.
- [ ] **i18n** — split the 281 KB single file into per-language resources; 10 languages loaded on demand; locale resolution and fallback identical to `i18next` behaviour.
- [ ] **Navigation** — library / news / stats / home, history (back/forward), command palette (Ctrl+K).
- [ ] **Toasts + notifications** — in-app toast queue, system notifications on session end.
- [ ] **Loading model** — never gate the first frame on I/O: cached library renders immediately, background work reports into a status area.
- [ ] **Accessibility pass** — focus rings, labels, reduced-motion equivalents for the two keyframes (`slideInUp`, `slideInLeft`).

---

## 📚 Phase 3 — Library Surface (4–6 weeks)

- [ ] **Sidebar** — folders, collections, developers, wishlist, notes, filters, sort, resize, minimal mode (all `sidebarShow*` settings).
- [ ] **Game list / grid** — virtualized (`DataTable` or `UniformList`), 8 sort modes, custom drag-and-drop order, selection, context menu.
- [ ] **Covers pipeline** — asset paths, cached decoded images, NSFW blur overlay, placeholder gradients, update badges.
- [ ] **Game detail** — overview, screenshots, tags, ratings (5 scales), stats, session history, version history, files, launch/stop, uninstall.
- [ ] **Migration wizard** — old folder → new folder path rewrite.
- [ ] **Search** — fuzzy library search, filters by source/completion/favourites/hidden/playing.

---

## 🗂 Phase 4 — Modals & Settings (5–7 weeks)

39 modals today; map them rather than rebuild concepts.

| Current | GPUI plan |
| --- | --- |
| SettingsModal (5134 lines, 7 tabs) | settings surface + tabbed panes, one view per tab |
| NotesModal, SessionNoteModal, WhatsNewModal | markdown/text editor pane (`Textarea`/`Editor`) |
| ManageCollectionsModal, CustomizeModal | forms over Dialog |
| SteamImportModal, SteamLibraryImportModal, LutrisImportModal, ItchImportModal, EpicStoreModal, EpicLegendaryImportModal, ExternalActivityImportModal, InteropImportModal, ZipInstallModal | file picker + progress job panel |
| F95LoginModal, DLsiteLoginModal, FakkuLoginModal | credentials form + embedded login flow over `reqwest` cookies |
| MetadataDiffModal, LinkPageModal, GameMapsModal, GameGuidesModal, AchievementTrackerModal | tables/lists over Dialog |
| ScreenshotAnnotateModal, ScreenshotComparisonModal | see Phase 6 |
| SaveTransferModal, SyncConflictModal, DiagnosticsModals, AppUpdateModal, UpdateModal, PulseModal, P2PChatModal, PluginsModal, SocialProvidersModal, ApiServerModal, WineSettingsModal, MediaInstallPreviewModal, YearInReviewModal, NsfwOverlay | component-by-component port |

- [ ] **Shared dialog/modal shell** — one stack, backdrop, focus trap, ESC handling.
- [ ] **Job panel** — background job queue UI (scan, metadata refresh, integrity check, vacuum, backups, update checker) with progress, retry, cancel.
- [ ] **Settings parity checklist** — every setting in `DEFAULT_SETTINGS` reachable and persisted.
- [ ] **Settings search** — fuzzy search across settings, integrations, vault entries, plugin panels.

---

## 🌐 Phase 5 — Metadata & Network (2–3 weeks)

- [ ] **Scrapers** — F95, DLsite, VNDB, MangaGamer, Johren, FAKKU, itch.io, Steam, Epic, IGDB, RAWG, MobyGames, SteamGridDB via core.
- [ ] **Optional F95 JSON provider (deferred from 1.x)** — `f95api.xyz` (unofficial, by Ryahn) already returns a parsed OP: `/v1/f95/handiwork?url=` gives version, engine, tags, `cover`/`banner`/`previews[]`, and `/v1/f95/handiwork/{id}/update-check` gives version drift, so it would remove the HTML selectors that broke in 1.10.2. Deferred because the scraper works: it needs an approval-based **per-user** key (120 rpm default) and still hands out raw `attachments.f95zone.to` URLs, so image auth stays our problem. When added, it must be an opt-in provider with the key in settings and the HTML parser as fallback — never a key baked into the client. The official F95zone Library talks to an internal API with no public access (API-access questions in its thread go unanswered), so there is nothing official to integrate against.
- [ ] **Session/cookie handling** — `reqwest_cookie_store` per source, login state checks, vault-backed secrets.
- [ ] **Custom metadata rules + templates** — import/export, matching by URL source.
- [ ] **Metadata queue** — concurrency, attempts, backoff, rate limits, health snapshot, per-source diagnostics.
- [ ] **News/RSS** — feed parsing, preview surface, wishlist actions.

---

## 📸 Phase 6 — Screenshots & Media (3–4 weeks)

- [ ] **Capture** — keep the existing Windows capture path; drop the HTML overlay dependency.
- [ ] **Gallery** — per-game grid, tags, export ZIP, folder open.
- [ ] **Annotator** — replace `<canvas>` with GPUI `Path`/`Canvas`: pen, shapes, arrows, text, undo/redo, save over PNG.
- [ ] **Comparison tool** — two panes, synced scroll/zoom, difference overlay, tag delta.
- [ ] **Replay clips** — buffer, saved clips list, trimming timeline.

---

## 🕹️ Phase 7 — Overlay, Rebuilt From Scratch (3–5 weeks)

Confirmed direction: the Tauri overlay does not work reliably, so it is not ported — it is redesigned and reimplemented.

- [ ] **Define the overlay contract** — window style (transparent, click-through by default, always-on-top), hit-testing regions, DPI and multi-monitor behaviour, per-game overrides.
- [ ] **Native window + compositor path** — decide between a GPUI window per frame and a lightweight separate process; document why.
- [ ] **Widgets** — session timer, screenshot toast, achievements tracker, notes, performance telemetry (`sysmonitor`), game controls.
- [ ] **Layout persistence** — drag/resize, per-game and per-profile layouts, safe defaults on first launch.
- [ ] **Input policy** — global hotkeys (Shift+Tab toggle, F10/F12 capture), focus routing that never steals input from the game.
- [ ] **Anti-cheat and injection safety** — no hooking beyond the current low-level keyboard hook; document what is deliberately avoided.
- [ ] **Crash isolation** — overlay failure never takes down the launcher; safe-mode fallback.
- [ ] **Verified against real games** — windowed, borderless and fullscreen-exclusive on Windows; record results per game.

---

## 🔗 Phase 8 — OS Integrations (3–4 weeks)

These come free with Tauri plugins today and must be written against `libmaly-platform`.

- [ ] **Tray** — menu, recent games, profile switching, tooltip with live session duration, left-click toggle.
- [ ] **Global shortcuts** — panic button, overlay toggle, capture hotkeys, rebindable.
- [ ] **Single instance + deep links** — forward `libmaly://` and CLI invocations to the running instance.
- [ ] **Autostart** — start minimized to tray.
- [ ] **Notifications** — session end, updates, import results.
- [ ] **CLI** — `launch`, `quick-launch-exe`, `quick-install-zip` against the new binary.
- [ ] **Discord Social SDK** — keep the dynamic-load pattern from `discord.rs`; presence, join secrets, friends snapshot.
- [ ] **EOS** — keep `eos.rs`; ownership and achievements queries.
- [ ] **Pulse P2P + friends activity** — peer discovery, relay capabilities, activity feed.
- [ ] **Local API server + WebSocket** — `api_server.rs` on `axum`; keep the SDK contract in `sdk/` valid.
- [ ] **Updater** — GitHub releases check, download, install; no Tauri updater plugin.
- [ ] **Webview host window** — `gpui-webview` behind a small `libmaly-platform` wrapper: F95/DLsite/Fakku sign-in, store pages, plugin panels. Spike before building it: focus and Tab order (the child HWND takes input on click), bounds/DPI sync on window resize, whether GPUI's winit message loop drives the WebView2 callbacks, and the cost of a second webview process (~80–120 MB measured in 1.x).

---

## 🧩 Phase 9 — Plugins (2–4 weeks, decision required)

Today: `metadata-source` plugins run JS in `boa_engine`; `ui-panel` plugins are `index.html` rendered in an `<iframe>`. GPUI cannot host an iframe.

- [ ] **Pick the panel strategy** — in preference order: (a) `gpui-shell`-style JS extensions from `gpui-kit`, one granted capability at a time; (b) declare panels as data (JSON/blocks) the host renders; (c) keep an optional webview window solely for plugin panels, per the Guiding Decision on webviews.
- [ ] **Manifest v2** — document the break, version the schema, migrate or reject v1 `ui-panel` plugins with a clear message.
- [ ] **Plugin permissions model** — network, filesystem, panel, local API, overlay.
- [ ] **Sandbox diagnostics** — plugin errors surface in the log viewer with per-plugin filtering.
- [ ] **Metadata-source parity** — existing JS plugins keep working under `boa_engine` with the same host functions.

---

## ⚡ Phase 10 — Performance Budget (2 weeks)

- [ ] **Cold start** — process → first frame < 150 ms; library visible < 300 ms; warm < 100 ms.
- [ ] **Never block first paint** — background scan, metadata refresh and update checks start after the first frame and report into the job panel.
- [ ] **Virtualization everywhere** — library list, data tables, gallery; no view building more than a screenful of elements.
- [ ] **Image discipline** — decode off the UI thread, cap cover resolution, cache by path + mtime.
- [ ] **Memory** — measure baseline with a 5 000-game library; set a ceiling and a regression check.
- [ ] **Instrumentation** — startup timings and frame-cost markers behind a debug flag, visible in the log viewer.

---

## 📦 Phase 11 — Packaging & Distribution (2–3 weeks)

- [ ] **Windows installer** — NSIS parity (languages, per-user install, embedded WebView2 no longer needed), MSI if requested.
- [ ] **Linux packages** — AppImage, deb, rpm.
- [ ] **CI** — build matrix, signed artifacts, checksums, draft release creation.
- [ ] **Migration on first launch** — detect a 1.x install, offer in-place state import, keep a backup before writing.
- [ ] **Rollback story** — a user can install 1.x again and keep working; document the state export path.
- [ ] **Icon/assets pipeline** — tray icons, window icons, installer art.

---

## ✅ Parity Checklist

Ship 2.0 only when every line here is checked against 1.10.x.

- [ ] Library scan (full + incremental), folder add/remove, path healing, integrity check, snapshots
- [ ] Metadata link/fetch/refresh/diff, all sources, custom rules and templates
- [ ] Stats, goals, backlog, cross-profile comparison, year in review
- [ ] Sessions: launch, monitoring, playtime, session notes, tray tooltip
- [ ] Collections, notes, tags, favourites, hidden, ghost mode, custom order
- [ ] Ratings (5 scales), completion status, milestones
- [ ] Screenshots: capture, annotate, compare, gallery, export, replay clips
- [ ] Saves: backup on exit, transfer, restore
- [ ] Sync/backup: providers, OAuth, conflict resolution, retention
- [ ] Social: identity keys, friends, activity feed, P2P chat, Discord, EOS
- [ ] Local API server + WebSocket + `sdk/` compatibility
- [ ] Plugins: metadata-source parity, panel strategy decided and documented
- [ ] Profiles: create/switch/compare, per-profile storage
- [ ] Themes: 27 built-ins, custom constructor, marketplace import, contrast safety
- [ ] i18n: 10 languages complete, no missing keys
- [ ] Overlay: works in windowed/borderless/fullscreen on Windows
- [ ] Packaging: install, update, uninstall, autostart, single instance, deep links
- [ ] Accessibility: keyboard-only pass, focus visibility, reduced motion

---

## ⚠️ Risks & Mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| `gpui-kit` / `gpui-rsx` churn (4 breaking releases in 2 months, pinned GPUI snapshot) | Builds break on upgrade | Pin exact versions + lockfile; upgrade deliberately at phase boundaries, never mid-phase |
| UI port takes longer than the estimate | 1.x ages, users wait | Phase 0 measures real throughput; scope phases by feature, not by file count |
| Plugin `ui-panel` break | User-visible regression | Decide strategy in Phase 9 before promising parity; announce the break early |
| Overlay blocks/hooks trigger anti-cheat | Reputational and legal risk | Keep the current low-level keyboard hook only; document avoided techniques; test per game |
| Two codebases drift during migration | Divergent behaviour, double bug fixing | Shared `libmaly-core` from Phase 1; 1.x keeps shipping from the same core |
| Data loss on migration | Worst-case failure | Bidirectional import/export, backup before first write, never auto-delete `state.json` |
| Accessibility regression vs web | Usability loss | Explicit pass in Phase 2 and in the parity checklist |
| Visual drift in fine details (`backdrop-filter`, scrollbars) | Design looks "off" | 1 occurrence of backdrop blur, 5 scrollbar rules: decide replacements in Phase 0, not at the end |
| Solo-dev bus factor | Stall | Every phase ends with a shippable 1.x-compatible state and documented decisions |

---

## 📊 Effort Estimate

Assumes one experienced Rust developer, gpui-kit + rsx adopted, overlay rewritten rather than ported.

| Scenario | Phases | Estimate |
| --- | --- | --- |
| Spike only (decision support) | 0 | 2–3 weeks |
| UI parity (design + library + modals + media) | 0–6 | 2,5–4 months |
| Full desktop parity (adds overlay, integrations, packaging) | 0–8, 10, 11 | 6–9 months |
| Full parity incl. plugin strategy | 0–11 | 7–10 months |

Does not include mobile, remote play, or any feature from [TODO.md](TODO.md) not present in 1.10.x.

---

## 🚫 Accepted Losses

- [ ] **HTML plugin panels** — replaced by the Phase 9 strategy; v1 `ui-panel` plugins will need a migration.
- [ ] **`backdrop-filter` blur** — one occurrence; replaced by a solid/elevated surface decision.
- [ ] **CSS custom scrollbar styling** — replaced by native scrollbars or a drawn scrollbar.
- [ ] **`marked` + `DOMPurify`** — replaced by `pulldown-cmark` + `StyledText`; HTML in notes is no longer rendered as HTML.
- [ ] **Web-based devtools** — replaced by GPUI inspector / `gpui-kit` testing harness.

---

## 🔀 Cut-over Plan

- [ ] **Feature-flagged alpha** — 2.0 ships side by side with 1.x (`Libmaly 2.0 (alpha)` in the installer), same app data dir until the import step runs.
- [ ] **Beta gate** — parity checklist ≥ 90%, zero data-loss reports, overlay verified on ≥ 10 games.
- [ ] **Release gate** — full checklist, migration tested from 1.10.x on Windows/Linux, rollback documented.
- [ ] **Post-release** — 1.x receives security and data-format fixes only for one minor cycle, then stops.
