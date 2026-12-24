# WinStream — Software Requirements Specification (SRS)

> [!NOTE]
> **v0.3.0 Architecture Status (2026-12-24):** WinStream now ships cross-platform (**Windows x64 NSIS `.exe`**, **Android ARM64 `.apk`** with Media3 ExoPlayer, plus **macOS DMG / unsigned iOS IPA** CI builds), a sandboxed **Mangayomi JS extension engine** (`rquickjs 0.15` + `scraper 0.29` + persistent cookies + AES/HMAC crypto + Cloudflare cookie/UA overrides + TTL cache + atomic `.bak` rollback), multi-device profile/playlist/watch-progress/extension-repo sync via `https://winstreamauth.pitchin.in`, SSRF-hardened local proxy & extension HTTP, strict Tauri CSP, `Ctrl+K` unified Command Palette, `ErrorBoundary` isolation, `hls.light.min.mjs`, SQLite `busy_timeout`/indices, and Vitest/ESLint verification. The V1 sections below remain for historical reference.

**Document Version:** 1.0  
**Date:** 2026-12-18  
**Target Platform:** Windows 10 / Windows 11 (x64)  
**Target Stack:** Tauri v2 (Rust) + React + TypeScript (Strict) + Tailwind CSS + Bundled SQLite (`rusqlite`) + External `mpv`  
**Related Design Specs:** [Design Standards](./design/DESIGN_STANDARDS.md) · [Design Tokens](./design/TOKENS.md) · [Component Blueprints](./design/COMPONENTS.md)

---

## 1. Introduction & Product Vision

### 1.1 Purpose
This Software Requirements Specification (SRS) defines the functional, architectural, interface, security, and verification requirements for **WinStream v1**, a lightweight native Windows desktop media hub inspired by **CloudStream** and **Mizuki**. WinStream eliminates Android emulation overhead by running natively on Windows via Tauri v2 and delegating all video decoding and rendering to a detached, hardware-accelerated `mpv` player process.

### 1.2 Scope Matrix (V1 In-Scope vs. V2 Deferred)

| Capability Area | V1 Committed Scope | V2+ Deferred Scope |
| :--- | :--- | :--- |
| **Plugin & Repository System** | Declarative JSON catalog repositories (`repoVersion: 1`) loaded via remote HTTPS URL or local JSON paste/import; built-in `winstream-demo` repository with live-verified public HLS streams; enable/disable/refresh/remove lifecycle. | Sandboxed JS/TS runtime extractors (e.g., QuickJS/Deno worker scrapers) and community plugin repository auto-discovery. |
| **Media Catalog & Details** | Browse & instant search across `Movies`, `Series`, and `Live`; Quick-Play on cards; slide-over Detail/Episode Drawer supporting Series `seasons[]`/`episodes[]`, multi-source/quality streams, HTTP headers, external subtitles, external metadata IDs, and Local Favorites. | Built-in metadata scraper fallback when repositories omit descriptions/posters; multi-user profiles. |
| **Video Engine (`In-App` + `mpv`)** | Seamless CloudStream/Mizuki-style in-app player (`hls.js` + hardware `<video>` + auto-hiding HUD + local Rust loopback HTTP header/CORS/SRT proxy, strictly destroyed on exit) as default playback, plus 1-click **Open in `mpv`** handoff / configurable external `mpv` (`--hwdec=auto-safe`, `--start=<sec>`, Windows Named Pipe JSON IPC) behind `PlayerBackend`; Missing `mpv` Setup Dialog (`winget install --id shinchiro.mpv -e`). | Android Media3/ExoPlayer or `libmpv` Kotlin Tauri bridge via `PlayerBackend`; optional embedded libmpv custom OSD or picture-in-picture overlay on desktop. |
| **Tracking & Watch History** | Local Continue Watching & Watch History with exact playback position/duration; full two-way **Simkl** integration (Device/PIN auth, delta list sync, real-time scrobbling, auto-complete at configurable threshold default 85%) behind a `TrackerProvider` trait. | Additional trackers (`AniList`, `Trakt`, `MyAnimeList`) implementing the same `TrackerProvider` interface. |
| **Persistence & Security** | Bundled SQLite (`rusqlite`, WAL mode + FTS5 search) in `app_data_dir()` + Windows Credential Manager (`keyring`) behind a `SecretStore` trait for OAuth tokens; strict `http(s)` URL validation and zero shell interpolation. | Android Keystore / `EncryptedSharedPreferences` implementing `SecretStore`; encrypted cloud backup / cross-device settings sync. |
| **Distribution** | Windows 10/11 x64 **NSIS Installer (`.exe`)** and **Portable Archive (`.zip`)**. | Android Phone & Tablet (**Tauri v2 Android `.apk` / `.aab`** sharing Rust core & React UI), code-signed silent auto-updater, and Windows ARM64 builds. |

### 1.3 Definitions & Acronyms
- **Repository (`repo`):** A validated JSON manifest (`repoVersion: 1`) containing metadata and one or more playable `MediaItem` entries.
- **Catalog:** The merged, searchable set of `MediaItem` entries across all currently **enabled** repositories.
- **Source (`StreamSource`):** A playable HLS (`.m3u8`) or MP4 stream link with optional quality label, HTTP request headers (`Referer`, `User-Agent`, `Origin`), and external subtitle tracks.
- **Scrobbling:** Automatic playback session reporting (`/scrobble/start`, `/pause`, `/stop`) driven by live `mpv` Named Pipe IPC telemetry.
- **CLS:** Cumulative Layout Shift.
- **WAL / FTS5:** SQLite Write-Ahead Logging and Full-Text Search v5.

---

## 2. System Architecture & Runtime Topology

### 2.1 High-Level Component Architecture

```mermaid
flowchart LR
  subgraph UI["WebView2 UI (React + TypeScript + Tailwind CSS)"]
    Views["6 Views: Browse, Search, Library, History, Plugins, Settings"]
    Drawer["MediaDetailDrawer & Modals (AddRepo, MpvSetup, SimklConnect)"]
    Store["Reactive App Store + Typed Tauri Client (src/lib/tauri.ts)"]
    Views --> Store
    Drawer --> Store
  end

  subgraph Rust["Tauri v2 Rust Core (src-tauri/src/)"]
    Cmds["commands.rs (#[tauri::command] IPC Boundary)"]
    Repo["repo.rs (HTTPS Fetch + Schema Validation)"]
    Storage["storage.rs (SQLite rusqlite WAL + FTS5)"]
    Mpv["player/mpv.rs (PlayerBackend: Detached mpv + Named Pipe IPC)"]
    Tracker["tracker/simkl.rs (TrackerProvider + AUTH V2 + Delta Sync + Scrobble)"]
    Secrets["secrets.rs (SecretStore: Windows keyring)"]
    Cmds --> Repo
    Cmds --> Storage
    Cmds --> Mpv
    Cmds --> Tracker
    Tracker --> Secrets
    Tracker --> Storage
    Mpv --> Storage
    Mpv --> Tracker
  end

  subgraph External["External Process & Services"]
    MpvProc["Detached mpv.exe (--hwdec=auto-safe, Named Pipe IPC)"]
    SimklApi["Simkl API v2 (https://api.simkl.com)"]
    RepoHost["Remote HTTPS JSON Manifests"]
  end

  Store <-->|"Typed invoke() & Tauri Events"| Cmds
  Mpv <-->|"\\.\pipe\winstream-mpv-<session>"| MpvProc
  Tracker <-->|"HTTPS JSON (Bearer Token)"| SimklApi
  Repo -->|"HTTPS GET (<= 5 MB)"| RepoHost
```

### 2.2 Module Boundaries
- **Frontend (`src/`):**
  - `src/lib/tauri.ts`: Sole gateway for `@tauri-apps/api/core` `invoke()` and `@tauri-apps/api/event` listeners; maps Rust `AppError` payloads into strongly typed errors.
  - `src/lib/plugins/schema.ts`: Zod v1 schemas mirroring Rust `serde` structs for runtime validation and field-level form diagnostics.
  - `src/store/useAppStore.ts`: Holds reactive catalog, active filters, watch history, library/Simkl sync snapshot, and toast queue.
  - `src/views/` & `src/components/`: Presentational and stateful views strictly following [Design Standards](./design/DESIGN_STANDARDS.md).
- **Backend (`src-tauri/src/`):**
  - `commands.rs`: Thin IPC boundary delegating to domain services.
  - `player/mod.rs` & `player/mpv.rs`: `PlayerBackend` trait isolating playback orchestration across platforms, implemented in V1 by Windows `mpv.rs` (executable discovery, argument sanitization, detached Windows spawning, and Named Pipe JSON IPC listener task) so V2 Android can swap in a Media3/ExoPlayer or `libmpv` Kotlin bridge cleanly.
  - `secrets.rs`: `SecretStore` trait isolating OAuth token persistence, implemented in V1 by Windows Credential Manager (`keyring`) so V2 Android can plug in Android Keystore without modifying tracker logic.
  - `storage.rs`: SQLite connection pool/handle, schema migrations, FTS5 indexing, history/library CRUD, and offline sync queue.
  - `repo.rs`: Safe HTTPS fetching (`reqwest`), payload size caps, and JSON structure parsing.
  - `tracker/mod.rs` & `tracker/simkl.rs`: `TrackerProvider` trait + Simkl OAuth, delta sync, and scrobble state machine.

### 2.3 `< 150 MB` Idle RAM Budget Strategy
1. **Zero In-WebView Decoding:** WinStream must never instantiate `<video>`, `hls.js`, `dash.js`, or WebRTC decoders inside WebView2.
2. **SQLite-Backed Querying:** Catalog search and large repository lists live in SQLite (`winstream.db`), querying paginated/filtered slices rather than holding duplicate uncompressed megabyte blobs across React state.
3. **Lazy Image Hydration:** Card thumbnails set `loading="lazy"`, `decoding="async"`, and explicit aspect boxes without preloading offscreen bitmaps.
4. **Detached `mpv` Isolation:** Video buffers (`--demuxer-max-bytes=50MiB`) reside solely inside the external `mpv.exe` OS process and are reclaimed immediately when `mpv` closes.

---

## 3. Functional Requirements (`FR-*`)

### 3.1 Navigation & Application Shell (`FR-NAV`)
- **`FR-NAV-01` Six-View Compact Sidebar:** The persistent left `<aside>` shall provide direct navigation across 6 views:
  1. `Home / Browse`
  2. `Search`
  3. `Library` (Local Favorites + Simkl Lists)
  4. `History` (Continue Watching + Watch History)
  5. `Plugins / Repos`
  6. `Settings`
- **`FR-NAV-02` Responsive Collapse:** At viewport widths `>= 1024px`, the sidebar defaults to `220px` expanded (with manual collapse toggle); below `1024px` (down to `960×640` minimum window size), it collapses cleanly to a `64px` icon rail with accessible `title` / tooltip labels.
- **`FR-NAV-03` Engine & Tracker Status Indicators:** The sidebar footer shall display live readiness indicators for:
  - `mpv` Engine (`mpv Ready` vs. clickable `mpv Missing` badge opening `MpvSetupDialog`)
  - Simkl Account (`Simkl: @username` / `Syncing...` vs. clickable `Connect Simkl` action opening `SimklConnectModal`).

### 3.2 Catalog Browsing, Search & Detail Drawer (`FR-CAT`)
- **`FR-CAT-01` Sticky Top Bar Filtering:** The `56px` sticky `<header>` shall provide an instant debounced search input (`150ms–200ms`) and category filter pills (`All`, `Movies`, `Series`, `Live`).
- **`FR-CAT-02` Keyboard Ergonomics:** Pressing `/` or `Ctrl+K` outside text inputs/modals shall focus the search bar; pressing `Esc` shall clear search focus or close the active drawer/modal.
- **`FR-CAT-03` Aspect-Locked Poster Grid:** Browse and Search views shall render an `auto-fill` responsive grid of `16:9` (default) or `2:3` aspect-locked cards displaying quality badge (`4K`, `1080p`, `720p`, `SD`, `HLS`), source plugin tag, and hover/focus Quick-Play button.
- **`FR-CAT-04` Slide-Over Detail & Episode Drawer (`MediaDetailDrawer`):** Clicking a media card body (outside its Quick-Play button) shall open a slide-over drawer displaying:
  - Full title, description, year, quality badges, source plugin tag, and external IDs if present.
  - **Movies / Live:** Source/quality selector list (when multiple sources exist) + primary **Play** / **Resume** button.
  - **Series:** Season selector tabs (`Season 1`, `Season 2`, ...) and ordered episode list showing episode number, title, duration, watched progress bar/checkmark, and per-episode **Play** / **Resume** button.
  - **Actions:** Local **Favorite** toggle button and **Simkl** status selector (`Watching`, `Plan to Watch`, `Completed`, `On Hold`, `Dropped`, or `Remove`) when connected.
- **`FR-CAT-05` Continue Watching Strip:** `Home / Browse` shall show a compact **Continue Watching** row above the main catalog whenever one or more items have partial watch progress (`> 0%` and `< 95%`, or recent unfinished episodes), hiding automatically when empty so the catalog remains above the fold.
- **`FR-CAT-06` SQLite FTS5 Search:** `Search` view shall perform prefix/substring queries via SQLite FTS5 (falling back safely for short `< 2` character queries), returning results in `< 50ms` for catalogs up to 10,000 items.

### 3.3 Plugin & Repository Management (`FR-REPO`)
- **`FR-REPO-01` Built-in Demo Plugin:** WinStream shall seed and enable the built-in `winstream-demo` repository on first launch using the 3 live-verified public HLS test streams defined in [verified-demo-streams.json](../.agents/skills/winstream-plugin-repos/references/verified-demo-streams.json) (`Big Buck Bunny`, `Tears of Steel`, `Apple BipBop Test Feed (fMP4)`).
- **`FR-REPO-02` Add Repository Flows:** Users shall add repositories via `AddRepoModal` using either:
  - **Remote JSON URL:** Rust fetches `http://` or `https://` manifest (`<= 5 MB`, `15s` timeout), avoiding WebView2 CORS restrictions.
  - **Local JSON Import / Paste:** User pastes raw JSON or picks a `.json` file from disk.
- **`FR-REPO-03` Dual Validation:** Every repository payload shall pass both Rust `serde` deserialization/URL validation and TypeScript Zod schema validation (`PluginRepositorySchema` v1). Invalid JSON or schema mismatches shall display exact field-level diagnostics inside `AddRepoModal` and emit an error toast without corrupting existing database records.
- **`FR-REPO-04` Repository Lifecycle:** Users shall be able to **Enable/Disable**, **Refresh** (remote URLs), and **Remove** any repository. If a remote refresh fails, WinStream shall preserve the previous valid cached catalog and notify via toast.
- **`FR-REPO-05` Immediate Reactivity & Persistence:** Every add, toggle, refresh, or remove mutation shall persist immediately in SQLite and update `Browse`, `Search`, and `Library` catalogs without restarting the app.
- **`FR-REPO-06` Restore Demo Plugin:** If the user removes `winstream-demo`, `Plugins / Repos` shall offer a one-click **Restore Demo Streams** action.

### 3.4 Native `mpv` Video Engine & Named Pipe IPC (`FR-MPV`)
- **`FR-MPV-01` Executable Discovery:** Before launching, `mpv.rs` shall check:
  1. Custom `mpv` executable path configured in Settings (if non-empty; errors explicitly if invalid).
  2. System `PATH` entries for `mpv.exe` / `mpv.com`.
- **`FR-MPV-02` Missing `mpv` Setup Dialog:** If `mpv` cannot be located, `launch_mpv` shall return `AppError::MpvNotFound` (containing `winget install mpv`) instead of crashing or showing an OS error popup. The UI shall open `MpvSetupDialog` featuring:
  - Copyable `winget install mpv` command block with one-click Copy button.
  - Optional custom `mpv.exe` path input + Save button.
  - **Re-check `mpv`** button that verifies detection live and dismisses the dialog when ready.
- **`FR-MPV-03` Detached Hardware-Accelerated Spawn:** When `mpv` is found and the stream URL passes strict `http://` / `https://` validation, WinStream shall spawn `mpv` directly (zero `cmd.exe` / PowerShell shell invocation) with:
  - Windows `creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)` and `Stdio::null()`.
  - Mandatory flags: `--hwdec=auto-safe`, `--cache=yes`, `--demuxer-max-bytes=50MiB`, `--force-window=immediate`, `--input-ipc-server=\\.\pipe\winstream-mpv-<session-id>`, `--title=<sanitized_title>`.
  - Conditional flags when applicable: `--start=<resume_seconds>` (if resuming `> 10s` and `< 95%`), `--http-header-fields=...` / `--user-agent=...` / `--referrer=...` (from sanitized source headers), `--sub-file=<validated_http_sub_url>` (for each subtitle track), and `--` immediately before the stream URL.
- **`FR-MPV-04` Bidirectional Named Pipe Telemetry:** Rust shall spawn an async pipe-reader task connecting to `\\.\pipe\winstream-mpv-<session-id>` once `mpv` starts, observing `time-pos`, `duration`, `pause`, and `eof-reached` properties:
  - Persist playback position to SQLite throttled every `5 seconds` (and immediately on pause, EOF, or pipe disconnect).
  - Emit `mpv://progress` events to the frontend so active UI progress bars update smoothly without polling.
- **`FR-MPV-05` Multi-Instance / Session Safety:** Each launch uses a unique `<session-id>` pipe name. If the user launches a new stream while an older session pipe exists, each pipe task tracks its own media item independently and cleans up resources automatically upon `mpv` exit.
- **`FR-MPV-06` Playback Toast Confirmation:** Successful spawn shall show a non-intrusive toast (`"Launched in mpv — <Title>"`).

### 3.5 Watch History & Resume (`FR-HIST`)
- **`FR-HIST-01` Automatic Recording:** Every successful `mpv` launch shall immediately record or upsert an entry in `watch_history` with `played_at`, `position_secs`, `duration_secs`, `completed`, `source_url`, and episode metadata (if Series).
- **`FR-HIST-02` Progress Visualization:** History rows and Series episode rows shall render a crisp Indigo progress bar showing watched percentage (`(position_secs / duration_secs) * 100`) and formatted timestamps (`tabular-nums`).
- **`FR-HIST-03` One-Click Exact Resume:** Clicking **Resume** on a History or Continue Watching item shall launch `mpv` with `--start=<position_secs>` when `position_secs >= 10` and item is not yet completed (`< 95%`), or from `0` if already completed.
- **`FR-HIST-04` Delete & Clear History:** Users shall be able to remove individual history entries or click **Clear History** (confirmed via inline UI confirmation—never `window.confirm()`).

### 3.6 Library View (`FR-LIB`)
- **`FR-LIB-01` Unified Personal Library:** The `Library` view shall provide segmented filter tabs:
  - `Favorites` (local SQLite favorites, works 100% offline without Simkl)
  - `Simkl: Watching`, `Plan to Watch`, `Completed`, `On Hold`, `Dropped` (populated when Simkl is connected and cached locally in SQLite for offline browsing).
- **`FR-LIB-02` Catalog Cross-Matching:** Each Simkl library entry cached locally shall resolve against enabled repository `media_items` using the matching hierarchy (`simklId` -> `imdbId` -> `tmdbId` -> `malId` -> normalized `title + year`):
  - **Matched:** Displays a primary **Play** / **Resume** CTA directly on the Library card.
  - **Unmatched (no installed repo carries it):** Displays poster/metadata + `"No stream source in enabled repos"` pill cleanly without breaking or showing fake streams.
- **`FR-LIB-03` Manual Refresh & Status Updates:** Users shall be able to trigger **Sync Now** from the Library header and change an item's Simkl list status directly from the Library card context action or `MediaDetailDrawer`.

### 3.7 Simkl Two-Way Sync & Scrobbling (`FR-SIMKL`)
- **`FR-SIMKL-01` Extensible `TrackerProvider` Trait:** All tracking operations in Rust shall implement a clean trait (`TrackerProvider`) so future trackers (`AniList`, `Trakt`) can plug in without modifying UI or `mpv` code.
- **`FR-SIMKL-02` Device / PIN Authentication (Simkl AUTH V2):**
  - Initiate PIN flow via `POST https://api.simkl.com/oauth2/device?client_id=<id>&app-name=WinStream&app-version=<ver>`.
  - Display the returned `user_code` and verification URL (`https://simkl.com/pin`, with clickable open-in-browser link and Copy Code button) inside `SimklConnectModal`.
  - Poll `POST https://api.simkl.com/oauth2/token` at the server-specified `interval` until authorized, expired, or cancelled.
  - Store the returned `access_token` securely in **Windows Credential Manager** via the Rust `keyring` crate (never plaintext in SQLite or `localStorage`).
  - Support clean disconnect via `POST https://api.simkl.com/oauth2/revoke` and deleting the credential from `keyring`.
- **`FR-SIMKL-03` Incremental Delta Sync:**
  - Call `GET /sync/activities` on startup (when connected) and on manual **Sync Now** to compare timestamps against cached `last_activities`.
  - Fetch deltas only for changed categories using `GET /sync/all-items/{type}/{status}?extended=full&date_from=<iso>` (`movies`, `shows`, `anime` across tracked statuses) and upsert into SQLite `simkl_list_items`. *(Exact status parameter slugs shall be verified against `https://api.simkl.org` before coding per Project Rule 1.)*
- **`FR-SIMKL-04` Real-Time Scrobbling From `mpv` IPC:**
  - Require a resolvable external ID (`simklId`, `imdbId`, `tmdbId`, or `malId`) or confirmed Simkl match before scrobbling (skip safely if unmatchable, such as the synthetic `Apple BipBop` test stream).
  - On stream playback start: send `POST /scrobble/start` with current `progress` %.
  - On `mpv` pause property flip (`pause: true`): send `POST /scrobble/pause`.
  - On `mpv` resume (`pause: false`): send `POST /scrobble/start`.
  - On `mpv` EOF or pipe close: calculate final `(position_secs / duration_secs) * 100`:
    - Send `POST /scrobble/stop`.
    - When percentage meets or exceeds user's configured completion threshold (default **`85%`**, noting Simkl server-side auto-completes at `>= 80%`), mark episode/movie completed locally (`watch_history.completed = 1`), ensure history sync via `POST /sync/history` if needed, and update Library state.
- **`FR-SIMKL-05` List Mutations:** Changing status (`Watching`, `Plan to Watch`, `Completed`, `On Hold`, `Dropped`) or removing from a list calls Simkl `/sync/add-to-list` / `/sync/history` / `/sync/history/remove` (verified against `api.simkl.org`) and updates local SQLite immediately.
- **`FR-SIMKL-06` Offline Mutation Queue:** If a scrobble stop, watched mark, or list update fails due to offline state or transient `5xx`/`429` error, enqueue the operation in SQLite `sync_queue` with retry backoff and flush automatically once connectivity returns.

### 3.8 Settings (`FR-SET`)
- **`FR-SET-01` `mpv` Configuration:** Input for custom `mpv.exe` path, **Re-check `mpv`** button, and live binary path/status readout.
- **`FR-SET-02` Playback & Sync Preferences:** Preferred card aspect ratio (`16:9` vs `2:3`), Simkl scrobble completion threshold slider/selector (`75%`–`95%`, default `85%`), and toggle for automatic Simkl background sync on startup.
- **`FR-SET-03` Simkl Account Management:** Connect/Disconnect Simkl account, display signed-in username/last sync timestamp, and **Sync Now** button.
- **`FR-SET-04` Local Data Diagnostics:** Display SQLite DB path (`app_data_dir()`), item/history counts, and **Export Repositories Backup (`.json`)** button.

---

## 4. External Interfaces, Schemas & Data Contracts

### 4.1 JSON Plugin Repository Schema (`repoVersion: 1`)

The schema remains 100% backward-compatible with compact single-`streamUrl` manifests (such as `verified-demo-streams.json`) while supporting full Series seasons/episodes, multi-source streams, HTTP headers, external subtitles, and Simkl/external IDs:

```json
{
  "repoVersion": 1,
  "id": "community-open-cinema",
  "name": "Open Cinema Catalog",
  "description": "Sample multi-format repository supporting movies, series, headers, subtitles, and tracker IDs.",
  "author": "Maintainer",
  "updatedAt": "2026-12-18",
  "items": [
    {
      "id": "bbb-mux-hls",
      "title": "Big Buck Bunny",
      "category": "movies",
      "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
      "streamType": "hls",
      "quality": "1080p",
      "aspectRatio": "16:9",
      "description": "Open animated short via Mux ABR HLS.",
      "year": 2008,
      "durationLabel": "09:56",
      "externalIds": {
        "imdbId": "tt1254207",
        "tmdbId": 10378
      },
      "sources": [
        {
          "label": "Mux Primary ABR",
          "url": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
          "streamType": "hls",
          "quality": "1080p",
          "headers": {
            "User-Agent": "WinStream/1.0"
          },
          "subtitles": [
            {
              "label": "English",
              "lang": "en",
              "url": "https://example.invalid/not-used-without-real-url.vtt"
            }
          ]
        }
      ]
    }
  ]
}
```

#### Schema Validation Rules
1. `repoVersion`: literal `1`.
2. `id`: lowercase alphanumeric + hyphens (`^[a-z0-9-]+$`, 2–64 chars).
3. `category`: `"movies" | "series" | "live"`.
4. **Playable payload invariant:** Every `movies` or `live` item must have either `streamUrl` (with `streamType` + `quality`) OR `sources.length >= 1`. Every `series` item must have `seasons` (`seasons[].episodes[]`, each episode having `episodeNumber >= 1`, `title`, and `streamUrl` or `sources.length >= 1`).
5. **Strict URL Guard:** All `streamUrl`, `sources[].url`, `posterUrl`, and `subtitles[].url` values must match `^https?://` and contain zero control characters.
6. **External IDs (`externalIds` optional object):** `simklId?: number`, `imdbId?: string`, `tmdbId?: number`, `malId?: number`.

> **Note:** Built-in `winstream-demo` ships strictly with the 3 live-verified HTTP 200 public HLS URLs (`test-streams.mux.dev`, `demo.unified-streaming.com`, `devstreaming-cdn.apple.com`) and zero `.invalid` URLs.

### 4.2 Tauri v2 IPC Commands & Events Contract

#### Commands (`invoke(...)`)
| Command | Request Payload | Response (`Result<T, AppError>`) | Description |
| :--- | :--- | :--- | :--- |
| `get_bootstrap_state` | — | `BootstrapState` | Returns repositories, catalog items, watch history, favorites, settings, Simkl connection summary, and initial `mpv` status. |
| `query_catalog` | `{ query: string, category: CategoryFilter, limit?: number, offset?: number }` | `CatalogPage` | FTS5 + category-filtered query from SQLite. |
| `get_media_detail` | `{ pluginId: string, itemId: string }` | `MediaDetail` | Fetches full seasons/episodes, sources, favorite flag, watch progress, and Simkl status. |
| `add_repo_from_url` | `{ url: string }` | `RepositorySummary` | Fetches HTTPS JSON in Rust, validates schema, persists to SQLite, rebuilds FTS5 index. |
| `add_repo_from_json` | `{ rawJson: string }` | `RepositorySummary` | Validates pasted/imported JSON and persists to SQLite. |
| `toggle_repo` | `{ repoId: string, enabled: boolean }` | `void` | Enables/disables repository and updates active catalog index. |
| `refresh_repo` | `{ repoId: string }` | `RepositorySummary` | Re-fetches remote repo URL; preserves cache on failure. |
| `remove_repo` | `{ repoId: string }` | `void` | Deletes repository and its catalog entries (cascade). |
| `restore_demo_repo` | — | `RepositorySummary` | Re-seeds built-in `winstream-demo`. |
| `check_mpv_status` | `{ customPath?: string }` | `MpvStatus` | Checks custom path or `PATH` for `mpv.exe`/`mpv.com`. |
| `launch_mpv` | `PlayRequest` | `LaunchResult` | Validates URL/headers/subs, spawns detached `mpv` with Named Pipe IPC, records history, starts IPC watcher. |
| `toggle_favorite` | `{ pluginId: string, itemId: string }` | `boolean` | Adds/removes item in `favorites` table. |
| `remove_history_entry` | `{ historyId: string }` | `void` | Deletes single history row. |
| `clear_watch_history` | — | `void` | Clears `watch_history` table. |
| `update_settings` | `AppSettingsPatch` | `AppSettings` | Persists settings (`customMpvPath`, `aspectRatio`, `scrobbleThreshold`, `autoSyncSimkl`). |
| `simkl_start_pin_auth` | — | `SimklPinChallenge` | Calls `/oauth2/device`, returns `userCode`, `verificationUrl`, `expiresIn`, `interval`. |
| `simkl_poll_pin_auth` | `{ deviceCode: string }` | `SimklAuthPollResult` | Polls `/oauth2/token`; on success saves token in `keyring` and returns user profile. |
| `simkl_disconnect` | — | `void` | Revokes token via `/oauth2/revoke` and removes from Windows Credential Manager. |
| `simkl_sync_now` | — | `SimklSyncSummary` | Flushes `sync_queue` and performs delta sync via `/sync/activities` + `/sync/all-items`. |
| `simkl_update_list_status` | `{ mediaIds: ExternalIds, status: SimklStatus }` | `void` | Updates list status on Simkl (or queues offline) and updates SQLite cache. |
| `export_repos_backup` | — | `string` | Returns sanitized JSON export of installed repository configs/URLs. |

#### Tagged Rust Error Union (`AppError`)
```rust
#[derive(Debug, serde::Serialize)]
#[serde(tag = "code", content = "details")]
pub enum AppError {
    MpvNotFound { install_command: String, searched_path: Option<String> },
    InvalidStreamUrl { reason: String },
    MpvSpawnFailed { message: String },
    RepoFetchFailed { url: String, message: String },
    RepoValidationFailed { message: String },
    RepoConflict { repo_id: String },
    StorageError { message: String },
    TrackerAuthFailed { provider: String, message: String },
    TrackerNetworkError { provider: String, message: String, queued: bool },
}
```

#### Backend-to-Frontend Events
- `mpv://progress`: `{ sessionId, pluginId, itemId, episodeKey?, positionSecs, durationSecs, paused, completed }`
- `mpv://ended`: `{ sessionId, pluginId, itemId, episodeKey?, finalPositionSecs, durationSecs, completed }`
- `simkl://sync-status`: `{ state: "idle" | "syncing" | "error" | "offline", lastSyncedAt?, queuedCount, message? }`

### 4.3 SQLite Database Schema (`app_data_dir()/winstream.db`)

SQLite operates in `WAL` mode (`PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;`):

| Table | Primary Key & Core Columns | Purpose |
| :--- | :--- | :--- |
| `repositories` | `id TEXT PK`, `name`, `description`, `author`, `source_type` (`builtin`\|`remote`\|`local`), `source_url`, `enabled INTEGER`, `updated_at`, `last_synced_at`, `raw_json` | Installed plugin repositories and cached manifest metadata. |
| `media_items` | `(plugin_id, item_id) PK`, `title`, `category`, `description`, `poster_url`, `aspect_ratio`, `quality`, `stream_type`, `stream_url`, `year`, `duration_label`, `simkl_id`, `imdb_id`, `tmdb_id`, `mal_id` | Flattened searchable items across repositories. |
| `media_items_fts` | `FTS5(plugin_id UNINDEXED, item_id UNINDEXED, title, description, quality, plugin_name)` | Sub-50ms full-text search index synced on repo mutations. |
| `episodes` | `(plugin_id, item_id, season_num, episode_num) PK`, `title`, `duration_label`, `stream_type`, `stream_url`, `quality` | Series episodes attached to parent `media_items`. |
| `stream_sources` | `id INTEGER PK`, `plugin_id`, `item_id`, `season_num`, `episode_num`, `label`, `url`, `stream_type`, `quality`, `headers_json`, `subtitles_json` | Multi-source/multi-quality links, headers, and subtitles for items or episodes. |
| `favorites` | `(plugin_id, item_id) PK`, `created_at` | Local user favorites (offline-capable). |
| `watch_history` | `id TEXT PK`, `plugin_id`, `item_id`, `episode_key`, `title`, `episode_title`, `stream_url`, `stream_type`, `quality`, `category`, `poster_url`, `position_secs`, `duration_secs`, `completed INTEGER`, `played_at` | Deduplicated Continue Watching & Watch History (`UNIQUE(plugin_id, item_id, episode_key)`). |
| `simkl_list_items` | `(simkl_id, media_type) PK`, `status`, `title`, `year`, `poster_url`, `imdb_id`, `tmdb_id`, `mal_id`, `watched_episodes`, `total_episodes`, `updated_at` | Local offline cache of user's Simkl lists. |
| `sync_queue` | `id INTEGER PK`, `provider`, `action_type`, `payload_json`, `attempts`, `next_retry_at`, `created_at` | Durable queue for offline Simkl scrobble/list mutations. |
| `app_settings` | `key TEXT PK`, `value_json` | Custom `mpv` path, aspect ratio preference, Simkl scrobble threshold (`85`), auto-sync toggle, `last_simkl_activities`. |

### 4.4 `mpv` Windows Named Pipe JSON IPC Flow

```mermaid
sequenceDiagram
  participant UI as React UI
  participant Rust as Rust mpv.rs & Tracker
  participant Pipe as \\.\pipe\winstream-mpv-<id>
  participant MPV as Detached mpv.exe

  UI->>Rust: invoke("launch_mpv", PlayRequest)
  Rust->>Rust: Validate http(s) URL + sanitize headers/subs
  Rust->>MPV: Spawn detached (hwdec=auto-safe, input-ipc-server=Pipe, --start=pos)
  Rust-->>UI: LaunchResult (sessionId) + Toast
  Rust->>Pipe: Connect async & send observe_property (time-pos, duration, pause, eof-reached)
  Rust->>Rust: Record watch_history + POST /scrobble/start (if Simkl matched)
  loop Playback Active
    MPV-->>Pipe: property-change events (time-pos / duration / pause)
    Pipe-->>Rust: Parse JSON lines
    Rust-->>UI: Emit mpv://progress (throttled)
    Rust->>Rust: Persist position_secs every 5s & on pause -> /scrobble/pause
  end
  MPV-->>Pipe: eof-reached / pipe closed
  Rust->>Rust: Finalize watch_history + check >= 85% -> POST /scrobble/stop (+ /sync/history)
  Rust-->>UI: Emit mpv://ended
```

---

## 5. Non-Functional & Security Requirements (`NFR-*`, `SEC-*`)

### 5.1 Performance & Resource Targets (`NFR-PERF`)
- **`NFR-PERF-01` Idle Memory:** Total WinStream WebView2 + Rust process working set at idle (after browsing catalog, without `mpv` running) shall stay **< 150 MB**.
- **`NFR-PERF-02` Startup Latency:** Cold launch to interactive first paint (loading cached SQLite catalog) shall complete in **< 1.5 seconds** on standard Windows SSD hardware.
- **`NFR-PERF-03` Zero Layout Shift:** Poster and card containers shall maintain `CLS = 0` via fixed `aspect-video` / `aspect-[2/3]` shells, geometry-matched skeletons, and SVG fallback artwork.

### 5.2 Security & Isolation (`SEC`)
- **`SEC-01` No Shell Execution:** Never pass URLs, titles, paths, headers, or subtitles through `cmd.exe`, `powershell.exe`, or shell interpolation. All `mpv` launches use `Command::args([...])` with `--` before the target URL.
- **`SEC-02` URL Allowlist:** Reject any stream URL, subtitle URL, poster URL, or remote repo URL whose scheme is not `http://` or `https://` (or `https://` preferred for remote manifests/API calls). Reject control characters (`\r`, `\n`, `\0`) and leading `-` option prefixes.
- **`SEC-03` Header & Title Sanitization:** Strip CR/LF/NUL characters from `--title` and HTTP header keys/values before passing them to `mpv`. Restrict custom header keys to safe playback headers (`Referer`, `Origin`, `User-Agent`, `Accept`).
- **`SEC-04` Secure Token Storage:** Simkl OAuth `access_token` shall be stored strictly in **Windows Credential Manager** via `keyring` (`service = "WinStream"`, `account = "simkl_oauth"`), never logged to stdout/stderr or written to unencrypted files.
- **`SEC-05` Client Credentials Hygiene:** The Simkl `client_id` required for Device/PIN public client auth shall be loaded via compile-time environment/config (`env!` / `.env` excluded from secrets leakage) and documented clearly for forks/local builds; never commit user tokens or `client_secret`s.
- **`SEC-06` Minimal Tauri v2 Capabilities:** `src-tauri/capabilities/default.json` shall enable only required window/event/dialog permissions—no unrestricted `fs:*` or `shell:*` wildcards.

### 5.3 Packaging & Distribution (`NFR-DIST`)
- **`NFR-DIST-01` Windows Targets:** Build configuration in `src-tauri/tauri.conf.json` shall produce:
  - **NSIS Windows Installer (`.exe`)** (`x86_64-pc-windows-msvc`).
  - **Portable Bundle (`.zip`)** containing `winstream.exe` and supporting portable runtime assets.
- **`NFR-DIST-02` Portable Data Option:** In Portable mode (e.g., presence of a `portable.flag` marker or `data/` directory beside `winstream.exe`), `storage.rs` may store `winstream.db` beside the executable; otherwise default to Tauri `app_data_dir()`.

### 5.4 Visual & Accessibility Compliance (`NFR-UX`)
- Adhere strictly to [DESIGN_STANDARDS.md](./design/DESIGN_STANDARDS.md), [TOKENS.md](./design/TOKENS.md), and [COMPONENTS.md](./design/COMPONENTS.md): Obsidian dark palette (`#09090b`, `#111114`, `#18181b`, `#27272a`), single Indigo accent (`#6366f1`), WCAG AA text contrast, visible `2px` focus rings, keyboard shortcuts (`/` / `Ctrl+K`, `Esc`), and reduced-motion compliance.

---

## 6. Verification & Acceptance Criteria Matrix

| ID | Verification Gate | Passing Criteria |
| :--- | :--- | :--- |
| **`VER-BUILD`** | Static typecheck & build (`npx.cmd tsc --noEmit`, `npm.cmd run build`, `cargo check`, `cargo test`) | Zero TypeScript errors, zero Vite warnings/errors, zero Rust warnings/errors, all unit tests pass. |
| **`VER-BOOT`** | Cold launch on Windows 10/11 (`npm.cmd run tauri dev` & built `.exe`) | Opens cleanly in `< 1.5s`, zero WebView2 console errors or unhandled promise rejections, idle RAM `< 150 MB`, demo catalog populated immediately. |
| **`VER-REPO`** | Add valid/invalid JSON & URL repos, toggle, refresh, remove, restart | Invalid JSON shows inline Zod/Rust diagnostic + toast without saving; valid repo updates Browse/Search/FTS5 immediately and persists in SQLite across restarts. |
| **`VER-MPV`** | Play with missing `mpv` vs. installed `mpv.exe` | Missing `mpv` displays `MpvSetupDialog` (`winget install mpv`) without crashing; installed `mpv` opens detached with `--hwdec=auto-safe`, tracks progress via Named Pipe IPC, updates History/Continue Watching, and resumes via `--start`. |
| **`VER-SIMKL`** | Connect PIN auth, sync lists, play matched item past `85%`, disconnect | Token stored in Windows Credential Manager; Simkl lists populate `Library`; playback updates `/scrobble/start`, `/pause`, `/stop` and marks watched; offline actions queue in `sync_queue` and flush on reconnect. |
| **`VER-BUNDLE`** | Production Tauri build (`npm.cmd run tauri build`) | Generates working NSIS `.exe` installer and portable `.zip` output. |

---

## 7. V2+ Evolution Roadmap

1. **Android Phone & Tablet Target (Tauri v2 Android):** Package `.apk` / `.aab` builds sharing ~80–85% of the codebase (React/TS UI + Rust SQLite catalog, repos, and two-way Simkl sync). Swap in an Android `PlayerBackend` (Kotlin Tauri plugin wrapping Media3/ExoPlayer or `libmpv` with HTTP headers, subtitles, and progress callbacks) and an Android `SecretStore` (Android Keystore / `EncryptedSharedPreferences`), and adapt `< 768px` phone viewports with a bottom navigation bar and bottom-sheet/full-screen `MediaDetailDrawer` featuring `44×44px` touch targets.
2. **Sandboxed Script Extractors:** Integrate an isolated runtime (e.g., QuickJS with strict capability-gated HTTP bindings) so CloudStream/Mizuki-style dynamic extractor scripts can run safely alongside declarative JSON repositories.
3. **Additional Trackers:** Implement `AniListProvider` and `TraktProvider` against the existing `TrackerProvider` trait.
4. **Extended Player Features:** Multi-audio/subtitle track switching from within WinStream's drawer via Named Pipe commands and optional Discord Rich Presence.
