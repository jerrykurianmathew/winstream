---
description: Strict architecture, module boundary, IPC, mpv spawning, and local persistence rules for WinStream.
---

# Architecture & Stack Rules

Follow [docs/SRS.md](../../docs/SRS.md), [winstream-tauri-architecture](../skills/winstream-tauri-architecture/SKILL.md), [winstream-mpv-player](../skills/winstream-mpv-player/SKILL.md), [winstream-plugin-repos](../skills/winstream-plugin-repos/SKILL.md), and [winstream-simkl-sync](../skills/winstream-simkl-sync/SKILL.md) when implementing application code.

## 1. Committed Stack

- **Desktop Shell & Backend:** Tauri v2 (`src-tauri/`) using Rust (`edition = "2021"` or newer).
- **Frontend:** React + TypeScript (`strict: true`) + Tailwind CSS + Vite.
- **Validation:** Zod for all external repository JSON, imported local JSON, settings payloads, and IPC inputs/outputs where schema validation applies.
- **Idle Memory Target:** Keep idle RAM under **150 MB**. Instantiate the built-in `hls.js` + `<video>` player (`VideoPlayerOverlay`) strictly on demand while playing and destroy `hls.js` / clear `<video>` on close so zero decoders or media buffers remain resident at idle; use `src-tauri/src/proxy.rs` for authenticated headers, CORS, and `.srt`->`.vtt` conversion, with 1-click fallback to detached external `mpv`.

## 2. Strict Modular Boundaries

Keep each concern in a dedicated, typed module rather than mixing UI, networking, storage, and process spawning:

- `src/components/` — Reusable UI primitives (`MediaCard`, `MediaDetailDrawer`, `VideoPlayerOverlay`, `MpvSetupDialog`, `AddRepoModal`, `SimklConnectModal`, skeletons, empty states, toast viewport).
- `src/views/` — Top-level views (`BrowseView`, `SearchView`, `LibraryView`, `HistoryView`, `PluginsView`, `SettingsView`).
- `src/lib/tauri.ts` — Single typed wrapper around `@tauri-apps/api/core` `invoke(...)` and `@tauri-apps/api/event` listeners. Components must never call raw `invoke` directly with untyped strings.
- `src/lib/plugins/` — Zod schemas, plugin repository parser/normalizer, built-in demo repository loader, and catalog filtering/search utilities.
- `src/store/` — Local reactive application state (catalog, repositories, library/favorites, watch history, Simkl sync snapshot, settings, active filters, toasts) synchronized with SQLite persistence.
- `src-tauri/src/player/` — `PlayerBackend` trait (`mod.rs`) and Windows `mpv.rs` implementation (`mpv` discovery, URL/header/subtitle sanitization, detached Windows spawning, and Named Pipe JSON IPC listener), keeping playback decoupled for future Tauri v2 Android (Media3/`libmpv`).
- `src-tauri/src/proxy.rs` — Ephemeral loopback (`127.0.0.1:0`) HTTP/1.1 proxy with per-session random tokens for injecting sanitized playback headers, CORS headers, M3U8 manifest URI rewriting, and `.srt` -> WebVTT conversion for the in-app player.
- `src-tauri/src/secrets.rs` — `SecretStore` trait wrapping Windows Credential Manager (`keyring` crate) in V1 so OAuth tokens stay cleanly portable to Android Keystore in V2.
- `src-tauri/src/storage.rs` — Bundled SQLite (`rusqlite`, WAL mode + FTS5) inside `app_data_dir()` (or portable `data/` folder) for repos, catalog, episodes, sources, favorites, watch progress, Simkl cache, and offline sync queue.
- `src-tauri/src/repo.rs` — Remote HTTPS JSON fetching (`reqwest`) and validation helpers.
- `src-tauri/src/tracker/` — `TrackerProvider` trait (`mod.rs`) and `simkl.rs` (AUTH V2 Device/PIN login, `keyring` credential storage, delta sync, real-time scrobbling, offline queue retries).
- `src-tauri/src/commands.rs` — Thin Tauri `#[tauri::command]` boundary delegating to domain modules and returning typed `Result<T, AppError>`.

## 3. TypeScript & Rust Contract Discipline

- **No `any`:** Set `"strict": true` and `"noImplicitAny": true` in `tsconfig.json`. Treat external data as `unknown` and narrow with Zod schemas or explicit type guards.
- **Structured Rust Errors:** Define a serializable tagged enum (`#[serde(tag = "code", content = "details")]`) for IPC errors (`MpvNotFound`, `InvalidStreamUrl`, `MpvSpawnFailed`, `RepoFetchFailed`, `RepoValidationFailed`, `RepoConflict`, `StorageError`, `TrackerAuthFailed`, `TrackerNetworkError`) so the UI handles missing `mpv`, invalid JSON, and offline sync states cleanly.
- **Explicit Capabilities:** Declare only required Tauri v2 permissions in `src-tauri/capabilities/default.json`. Never grant wildcard filesystem or shell permissions.

## 4. `mpv` Process Safety & Hardware Acceleration

- **Detection Order:** Check custom user-configured `mpv` path (from Settings) if non-empty, then search `PATH` for `mpv.exe` / `mpv.com`.
- **Missing Binary Handling:** If `mpv` is not found, return a structured `MpvNotFound` error containing `"winget install mpv"`. Never crash, panic, or swallow the error silently; surface the actionable Missing `mpv` Setup Dialog.
- **Detached Launch & Flags:** Spawn `mpv` directly via `std::process::Command` (never via `cmd /C` or PowerShell string interpolation) with:
  - `--hwdec=auto-safe`
  - `--cache=yes`
  - `--demuxer-max-bytes=50MiB`
  - `--force-window=immediate`
  - `--input-ipc-server=\\.\pipe\winstream-mpv-<session-id>`
  - `--title=<sanitized_title>`
  - Conditional `--start=<resume_seconds>`, sanitized `--http-header-fields` / `--user-agent` / `--referrer`, validated `--sub-file=<http_sub_url>` tracks, and `--` followed by the validated stream URL.
- **Named Pipe Telemetry:** Observe `time-pos`, `duration`, `pause`, and `eof-reached` over the Windows Named Pipe to persist playback progress, emit `mpv://progress` / `mpv://ended` events, support exact-timestamp resume, and drive Simkl scrobbling.
- **Windows Creation Flags:** Use `DETACHED_PROCESS` and `CREATE_NO_WINDOW` with `Stdio::null()` so `mpv` survives independently without flashing a console window or blocking Tauri.
- **URL & Header Guard:** Allow only `http://` and `https://` stream and subtitle URLs. Reject empty URLs, `file://`, `javascript:`, CR/LF/NUL control characters, or leading `-` arguments.

## 5. Offline-First Local Storage & Secrets

- Persist installed repositories, enabled/disabled plugin flags, catalog/episode/source records, favorites, watch progress/history, Simkl list cache, offline `sync_queue`, and user settings in bundled SQLite (`winstream.db`, WAL + FTS5) so the app launches instantaneously offline.
- Store Simkl OAuth tokens strictly inside **Windows Credential Manager** via the `keyring` crate—never in plaintext SQLite, JSON, or `localStorage`.
- Every repository, favorite, history, and library mutation must persist immediately across restarts.
