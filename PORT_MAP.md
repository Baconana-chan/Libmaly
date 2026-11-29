# 🗺 Port Map — Libmaly 1.x → 2.0 (Rust / GPUI)

Living inventory of every file that has to be ported, replaced or retired for 2.0, with a progress
figure that can be updated without re-reading the code. Companion to [TODO_2.0.md](TODO_2.0.md)
(plan, phases, gates) — this file answers only one question: **«где мы сейчас в процентах?»**

Last update: **2026-11-28** · Phase 0 closed.

---

## 📊 How the percentages work

- Weight is **lines of code**, not file count: a 4 999-line `SettingsModal` at 100% moves the total by
  11 pp, a 68-line login modal by 0.15 pp. Line counts are `wc -l` on the 1.x tree at the time of the
  last update, so they stay comparable.
- A file is **100%** only when its 2.0 replacement is feature-complete *and* passes the parity check
  from `TODO_2.0.md` (side-by-side screenshot at the same width + the checklist for that screen).
- **◐ partial** percentages are honest fractions of the file's markup that already exists in a spike:
  `GameDetail` is 30% because the header, action row, overview, screenshots and the stats rail are
  ported, and everything below them is not.
- The backend is **not rewritten**, it is **extracted**: `src-tauri/src/*.rs` is already Rust, but it is
  welded to Tauri (`AppHandle`, `emit`, `#[tauri::command]`). Those lines count in a separate
  denominator.

### Headline

| Track | Files | Lines | Done | Progress |
| --- | --- | --- | --- | --- |
| Frontend → `libmaly-ui` (TS/TSX/CSS) | 90 | 43 827 | ≈ 1 425 | `██░░░░░░░░░░░░░░░░░░` **3.3%** |
| Backend → `libmaly-core` (Rust, extracted) | 24 | 28 086 | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** |
| **Whole 2.0 port** | 114 | 71 913 | ≈ 1 425 | `█░░░░░░░░░░░░░░░░░░░` **2.0%** |

---

## 🧱 Where the code goes

```text
libmaly-core      scanner, SQLite store, metadata, stats, sync schema, vault,
                  save transfer            ← src/core/, src/lib/, src-tauri/src/
libmaly-platform  tray, hotkeys, autostart, single instance, deep links,
                  notifications, process launch, screen capture
libmaly-ui        GPUI views, Theme, i18n, navigation, virtualized lists
                  ← src/App.tsx, src/components/, src/App.css
libmaly-overlay   native in-game overlay (own entry point)
                  ← src/gameOverlay.tsx, src/screenshotOverlay.tsx
libmaly-app       binary wiring: opens the window, spawns services, owns state
```

```mermaid
flowchart LR
    core[libmaly-core<br/>domain + SQLite]
    platform[libmaly-platform<br/>OS glue]
    ui[libmaly-ui<br/>GPUI + Theme]
    overlay[libmaly-overlay<br/>native overlay]
    app[libmaly-app<br/>binary]
    platform --> core
    ui --> core
    overlay --> core
    app --> ui
    app --> platform
    app --> core
```

---

## 🎯 Progress by area

| Area | Files | Lines | Share | Done | Progress | Phase |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| Shell & entry (`App.tsx`, `main.tsx`, i18n, hooks) | 4 | 13 676 | 31% | ≈ 713 | `█░░░░░░░░░░░░░░░░░░░` **5%** | 2 |
| Styles (`App.css` → `Theme`) | 1 | 1 131 | 3% | ≈ 113 | `██░░░░░░░░░░░░░░░░░░` **10%** | 2 |
| Views (`StatsView`, `HomeView`, `FeedView`) | 3 | 2 769 | 6% | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** | 3–4 |
| Game detail (`GameDetail`, `InGameGallery`) | 2 | 2 383 | 5% | ≈ 599 | `██████░░░░░░░░░░░░░░` **25%** | 3 |
| Command palette | 1 | 186 | 0.4% | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** | 2 |
| Modals | 38 | 17 472 | 40% | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** | 4–6 |
| Common (`NsfwOverlay`) | 1 | 58 | 0.1% | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** | 6 |
| Overlays (`gameOverlay`, `screenshotOverlay`) | 2 | 1 624 | 4% | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** | 7 |
| Core & types (`src/core`, `src/types`) | 14 | 3 051 | 7% | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** | 1 |
| API wrappers (`src/lib`) | 23 | 1 477 | 3% | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** | 1 |
| **Frontend total** | **90** | **43 827** | **100%** | **≈ 1 425** | `██░░░░░░░░░░░░░░░░░░` **3.3%** | — |
| Backend extraction (`src-tauri/src`) | 24 | 28 086 | — | 0 | `░░░░░░░░░░░░░░░░░░░░` **0%** | 1 |

---

## 🚪 Shell & entry — Phase 2

| File | Lines | 2.0 target | % | Note |
| --- | ---: | --- | ---: | --- |
| `src/App.tsx` | 7 132 | `ui/src/app.rs` + `ui/src/screens/*` | **10%** | Topbar, sidebar, navigation and `GameDetail` host ported in the spike; every other screen is still 1.x-only |
| `src/i18n/index.ts` | 6 453 | `ui/src/i18n.rs` + JSON catalogues | 0% | Stays data, not code: same 10 languages, loaded as JSON |
| `src/main.tsx` | 12 | `app/src/main.rs` | 0% | Bootstrap is replaced by window creation + SQLite open |
| `src/hooks/useVirtualList.ts` | 79 | kit `VirtualList` | 0% | Hook disappears; 5 000-row virtualization already proven |

## 🎨 Styles — Phase 2

| File | Lines | 2.0 target | % | Note |
| --- | ---: | --- | ---: | --- |
| `src/App.css` | 1 131 | `ui/src/theme.rs` | **10%** | 45 of 508 tokens modelled (`dark`/`light`/`oled` as sparse overrides); 24 themes and the custom constructor are not |

## 📚 Views — Phase 3–4

| File | Lines | 2.0 target | % | Phase |
| --- | ---: | --- | ---: | --- |
| `src/components/views/StatsView.tsx` | 2 014 | `ui/src/screens/stats.rs` | 0% | 4 |
| `src/components/views/HomeView.tsx` | 384 | `ui/src/screens/home.rs` | 0% | 3 |
| `src/components/views/FeedView.tsx` | 371 | `ui/src/screens/feed.rs` | 0% | 4 |

## 🎮 Game detail — Phase 3

| File | Lines | 2.0 target | % | Note |
| --- | ---: | --- | ---: | --- |
| `src/components/game/GameDetail.tsx` | 1 997 | `ui/src/screens/game_detail.rs` | **30%** | Compact header, action row, Overview, Screenshots, Your Stats + 7-day chart, Status, Rating ported. Notes, collections, saves, achievements, guides and the artwork mode are not |
| `src/components/InGameGallery.tsx` | 386 | `ui/src/screens/gallery.rs` | 0% | Needs the media pipeline from Phase 6 |
| `src/components/CommandPalette.tsx` | 186 | kit `command` | 0% | Kit ships the widget; wiring to actions is ours |

## 🗂 Modals — Phase 4–6

38 files, 17 472 lines, 0% ported. Destination is one module per modal under `ui/src/modals/`.

| File | Lines | Phase | Note |
| --- | ---: | --- | --- |
| `SettingsModal.tsx` | 4 999 | 4 | Largest single file in the project; kit covers every control type, the tabs are ours |
| `SocialProvidersModal.tsx` | 1 466 | 7 | Provider list + auth flows |
| `PulseModal.tsx` | 1 260 | 7 | Social pulse feed |
| `CustomizeModal.tsx` | 909 | 4 | Theme constructor over the `Theme` struct |
| `EpicStoreModal.tsx` | 765 | 5 | Store bridge |
| `DecentralizedShareModal.tsx` | 748 | 7 | Peer sharing |
| `PluginsModal.tsx` | 674 | 9 | Decision required: HTML panels cannot be hosted |
| `WineSettingsModal.tsx` | 624 | 4 | Linux prefix settings |
| `P2PChatModal.tsx` | 534 | 7 | Chat over the P2P transport |
| `DiagnosticsModals.tsx` | 492 | 4 | Log + health views |
| `ItchImportModal.tsx` | 391 | 5 | Importer |
| `ScreenshotComparisonModal.tsx` | 368 | 6 | Needs a canvas |
| `ApiServerModal.tsx` | 340 | 4 | Local API |
| `GameGuidesModal.tsx` | 331 | 5 | Network content → markdown view |
| `GameMapsModal.tsx` | 298 | 5 | Map viewer |
| `SaveTransferModal.tsx` | 270 | 5 | Save sync |
| `SteamLibraryImportModal.tsx` | 259 | 5 | Importer |
| `EpicLegendaryImportModal.tsx` | 233 | 5 | Importer |
| `UpdateModal.tsx` | 223 | 4 | Updater UI |
| `YearInReviewModal.tsx` | 222 | 4 | Stats recap |
| `LinkPageModal.tsx` | 214 | 5 | Metadata sources |
| `SyncConflictModal.tsx` | 193 | 5 | Conflict resolution |
| `MediaInstallPreviewModal.tsx` | 191 | 5 | Install preview |
| `AchievementTrackerModal.tsx` | 171 | 7 | Achievements |
| `ScreenshotAnnotateModal.tsx` | 152 | 6 | Needs a canvas |
| `SteamImportModal.tsx` | 151 | 5 | Importer |
| `InteropImportModal.tsx` | 115 | 5 | Importer |
| `LutrisImportModal.tsx` | 109 | 5 | Importer |
| `ManageCollectionsModal.tsx` | 97 | 4 | Collections |
| `SessionNoteModal.tsx` | 93 | 4 | Session notes |
| `ZipInstallModal.tsx` | 86 | 4 | Archive install |
| `NotesModal.tsx` | 81 | 4 | Markdown notes (kit markdown already proven) |
| `DLsiteLoginModal.tsx` | 77 | 7 | Provider login |
| `FakkuLoginModal.tsx` | 70 | 7 | Provider login |
| `MetadataDiffModal.tsx` | 69 | 5 | Diff view (kit `diff`) |
| `F95LoginModal.tsx` | 68 | 7 | Provider login |
| `AppUpdateModal.tsx` | 68 | 4 | Update prompt |
| `WhatsNewModal.tsx` | 61 | 4 | Changelog |

## 🖼 Overlays & NSFW — Phase 6–7

| File | Lines | 2.0 target | % | Note |
| --- | ---: | --- | ---: | --- |
| `src/gameOverlay.tsx` | 1 336 | `overlay/src/*` | 0% | Rebuilt from scratch; the Tauri overlay does not work today |
| `src/screenshotOverlay.tsx` | 288 | `overlay/src/capture.rs` | 0% | Region capture + annotation |
| `src/components/common/NsfwOverlay.tsx` | 58 | `ui/src/components/nsfw.rs` | 0% | Blur pipeline not proven yet |

## ⚙️ Core & types — Phase 1

| File | Lines | 2.0 target | % | Note |
| --- | ---: | --- | ---: | --- |
| `src/types/index.ts` | 1 112 | `core/src/model.rs` | 0% | Single source of truth becomes serde structs |
| `src/core/metadataUtils.ts` | 464 | `core/src/metadata/util.rs` | 0% | HTML parsing already has Rust equivalents in `metadata.rs` |
| `src/core/mediaPlaybackKnowledge.ts` | 369 | `core/src/media/knowledge.rs` | 0% | Static tables |
| `src/core/helpers.ts` | 324 | `core/src/util.rs` | 0% | |
| `src/core/syncTypes.ts` | 157 | `core/src/sync/schema.rs` | 0% | |
| `src/core/constants.ts` | 141 | `core/src/constants.rs` | 0% | |
| `src/core/game.ts` | 136 | `core/src/game.rs` | 0% | |
| `src/core/winetricksSupport.ts` | 99 | `core/src/wine/winetricks.rs` | 0% | |
| `src/core/shaderCache.ts` | 90 | `core/src/media/shader_cache.rs` | 0% | |
| `src/core/scanner.ts` | 56 | `core/src/scanner.rs` | 0% | |
| `src/core/layout.ts` | 44 | `core/src/layout.rs` | 0% | |
| `src/core/gameAchievements.ts` | 35 | `core/src/achievements.rs` | 0% | |
| `src/core/index.ts` | 23 | — | 0% | Re-export barrel, disappears |
| `src/vite-env.d.ts` | 1 | — | 0% | Ambient types for the webview; disappears with Vite |

## 🔌 API wrappers — Phase 1

These are the `invoke()` surface; in 2.0 they become direct `libmaly-core` calls, so most of them
collapse into type conversions. 21 of the 23 files are 1-line re-exports.

| File | Lines | 2.0 target | % |
| --- | ---: | --- | ---: |
| `src/lib/socialProviders.ts` | 212 | `core/src/social/providers.rs` | 0% |
| `src/lib/pulse.ts` | 192 | `core/src/social/pulse.rs` | 0% |
| `src/lib/appStorage.ts` | 145 | `core/src/store/bootstrap.rs` | 0% |
| `src/lib/trending.ts` | 126 | `core/src/metadata/trending.rs` | 0% |
| `src/lib/eos.ts` | 117 | `core/src/eos.rs` | 0% |
| `src/lib/plugins.ts` | 111 | `core/src/plugins.rs` | 0% |
| `src/lib/socialIdentity.ts` | 104 | `core/src/social/identity.rs` | 0% |
| `src/lib/friendActivity.ts` | 98 | `core/src/social/friends.rs` | 0% |
| `src/lib/p2pChat.ts` | 91 | `core/src/p2p/chat.rs` | 0% |
| `src/lib/profileStorage.ts` | 85 | `core/src/store/profiles.rs` | 0% |
| `src/lib/decentralizedShare.ts` | 60 | `core/src/p2p/share.rs` | 0% |
| `src/lib/sync.ts` | 56 | `core/src/sync/mod.rs` | 0% |
| `src/lib/apiServer.ts` | 54 | `core/src/api/server.rs` | 0% |
| `src/lib/metadata.ts` | 17 | `core/src/metadata/mod.rs` | 0% |
| `src/lib/{constants,game,helpers,layout,scanner,shaderCache,mediaPlaybackKnowledge,gameAchievements,winetricksSupport}.ts` | 9 × 1 | — | 0% |

## 🦀 Backend extraction — Phase 1

Already Rust; the work is removing Tauri from it, not rewriting behaviour.

| File | Lines | Extracted | Note |
| --- | ---: | ---: | --- |
| `src-tauri/src/lib.rs` | 9 754 | 0% | 102 commands + app wiring; splits into core services + an `app` adapter |
| `src-tauri/src/metadata.rs` | 4 044 | 0% | |
| `src-tauri/src/sync.rs` | 1 434 | 0% | |
| `src-tauri/src/discord.rs` | 1 274 | 0% | → `libmaly-platform` (presence) |
| `src-tauri/src/eos.rs` | 1 094 | 0% | |
| `src-tauri/src/itch.rs` | 937 | 0% | |
| `src-tauri/src/screenshot.rs` | 922 | 0% | → `libmaly-platform` (capture) |
| `src-tauri/src/p2p_chat.rs` | 874 | 0% | |
| `src-tauri/src/custom_metadata.rs` | 868 | 0% | |
| `src-tauri/src/pulse.rs` | 856 | 0% | |
| `src-tauri/src/social_providers.rs` | 853 | 0% | |
| `src-tauri/src/api_server.rs` | 808 | 0% | |
| `src-tauri/src/replay.rs` | 806 | 0% | |
| `src-tauri/src/updater.rs` | 627 | 0% | |
| `src-tauri/src/decentralized_share.rs` | 559 | 0% | |
| `src-tauri/src/plugin_manager.rs` | 533 | 0% | Phase 9 decision |
| `src-tauri/src/save_transfer.rs` | 402 | 0% | |
| `src-tauri/src/trending.rs` | 347 | 0% | |
| `src-tauri/src/social_identity.rs` | 307 | 0% | |
| `src-tauri/src/friend_activity.rs` | 290 | 0% | |
| `src-tauri/src/sysmonitor.rs` | 244 | 0% | → `libmaly-platform` (process launch/monitor) |
| `src-tauri/src/vault.rs` | 171 | 0% | |
| `src-tauri/src/data_paths.rs` | 76 | 0% | |
| `src-tauri/src/main.rs` | 6 | 0% | Tauri entry point, deleted |

Also deleted with the Tauri shell: `index.html`, `overlay.html`, `ddg.html`, `src-tauri/tauri.conf.json`,
the webview bootstrap and the 1.2 MB JS bundle. None of them has a 2.0 replacement.

---

## 🔄 Update log

Append one line per update; the table numbers above should match the newest entry.

| Date | Change | Frontend done | Overall |
| --- | --- | ---: | ---: |
| 2026-11-27 | Phase 0: `GameDetail` compact header, action row, overview, screenshots, stats rail; shell topbar + sidebar; 45 theme tokens, 3 themes | ≈ 3.3% | ≈ 2.0% |
| 2026-11-28 | Phase 0 closed: kit/markdown/virtualization/table/OS probes pass, base switches to `gpui-kit` + `gpui-pre` | ≈ 3.3% | ≈ 2.0% |

## 📏 How to update this file

1. Port a file → change its `%` and subtract nothing else; the summary rows are weighted sums, so
   recompute only the area and headline tables.
2. Never mark a file 100% without the parity screenshot from `TODO_2.0.md` for that screen.
3. When the 1.x tree changes, re-run
   `find src -type f \( -name '*.ts' -o -name '*.tsx' -o -name '*.css' \) -exec wc -l {} +`
   so the denominator stays honest, and note it in the update log.
