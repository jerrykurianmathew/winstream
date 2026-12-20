---
name: winstream-tauri-architecture
description: >-
  Guides the WinStream Tauri v2, React, TypeScript, and Rust architecture,
  IPC contracts, capabilities, offline-first persistence, and < 150 MB idle
  RAM budget. Use whenever scaffolding, extending, or auditing WinStream modules.
---

# WinStream Tauri v2 Architecture

## 1. Pre-Coding Verification

Before creating or modifying source files:
1. Read `package.json`, `tsconfig.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`.
2. Query **Context7** (`resolve-library-id` -> `query-docs`) for exact Tauri v2, React, Tailwind CSS, and Zod APIs installed in the workspace—never mix Tauri v1 (`@tauri-apps/api/tauri`) with Tauri v2 (`@tauri-apps/api/core`).

## 2. Canonical Folder Tree

```text
d:\Projects\streamercloud\
├── AGENTS.md
├── package.json
├── tsconfig.json
├── vite.config.ts
├── index.html
├── .agents/
│   ├── rules/
│   └── skills/
├── docs/
│   └── design/
├── src/
│   ├── main.tsx
│   ├── App.tsx
│   ├── styles/
│   │   └── tokens.css              # Tailwind v4 @theme + CSS variables
│   ├── types/
│   │   └── media.ts                # Shared TS types inferred from Zod / IPC
│   ├── lib/
│   │   ├── tauri.ts                # Typed invoke() client + error narrowing
│   │   └── plugins/
│   │       ├── schema.ts           # Zod schemas for repo JSON & state
│   │       ├── demoRepo.ts         # Built-in verified public HLS catalog
│   │       └── catalog.ts          # Debounced search & category filtering
│   ├── store/
│   │   └── useAppStore.ts          # Offline-first state + persistence sync
│   ├── components/
│   │   ├── Sidebar.tsx
│   │   ├── TopBar.tsx
│   │   ├── MediaGrid.tsx
│   │   ├── MediaCard.tsx
│   │   ├── MediaDetailDrawer.tsx   # Seasons/episodes, multi-source, Favorite & Simkl controls
│   │   ├── MpvSetupDialog.tsx
│   │   ├── AddRepoModal.tsx
│   │   ├── SimklConnectModal.tsx   # Device/PIN OAuth dialog
│   │   ├── Skeletons.tsx
│   │   ├── EmptyState.tsx
│   │   └── ToastViewport.tsx
│   └── views/
│       ├── BrowseView.tsx
│       ├── SearchView.tsx
│       ├── LibraryView.tsx         # Favorites + cached Simkl lists
│       ├── HistoryView.tsx
│       ├── PluginsView.tsx
│       └── SettingsView.tsx
└── src-tauri/
    ├── Cargo.toml
    ├── tauri.conf.json             # Windows x64 NSIS (.exe) + Portable (.zip) targets
    ├── capabilities/
    │   └── default.json            # Minimal explicit Tauri v2 permissions
    └── src/
        ├── main.rs
        ├── lib.rs                  # Plugin setup & invoke_handler registration
        ├── error.rs                # Tagged AppError enum for clean IPC
        ├── player/
        │   ├── mod.rs              # PlayerBackend trait (cross-platform playback seam)
        │   └── mpv.rs              # Windows mpv probe, detached spawn & Named Pipe IPC
        ├── secrets.rs              # SecretStore trait + Windows Credential Manager (keyring)
        ├── repo.rs                 # Safe HTTPS repo JSON fetch & validation
        ├── storage.rs              # Bundled SQLite (rusqlite WAL + FTS5) persistence
        ├── tracker/
        │   ├── mod.rs              # TrackerProvider trait + shared sync queue types
        │   └── simkl.rs            # Simkl AUTH V2, keyring storage, delta sync & scrobble
        └── commands.rs             # Thin #[tauri::command] entrypoints
```

## 3. Typed IPC Contract Pattern

Keep Rust-to-TypeScript contracts strict and machine-readable:

- **Rust (`src-tauri/src/error.rs`):** Serialize errors as a tagged union (matching [docs/SRS.md](../../../docs/SRS.md)):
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
- **TypeScript (`src/lib/tauri.ts`):** Wrap every `invoke<T>()` call and `@tauri-apps/api/event` listener (`mpv://progress`, `mpv://ended`, `simkl://sync-status`) in typed wrappers throwing a narrowed `WinStreamIpcError`. Never pass `any` across component props or store actions.
- **Core Tauri Commands (full contract in [docs/SRS.md](../../../docs/SRS.md)):**
  - `get_bootstrap_state()`, `query_catalog(...)`, `get_media_detail(...)`
  - `add_repo_from_url(...)`, `add_repo_from_json(...)`, `toggle_repo(...)`, `refresh_repo(...)`, `remove_repo(...)`, `restore_demo_repo()`
  - `check_mpv_status(...)`, `launch_mpv(...)`
  - `toggle_favorite(...)`, `remove_history_entry(...)`, `clear_watch_history()`, `update_settings(...)`
  - `simkl_start_pin_auth()`, `simkl_poll_pin_auth(...)`, `simkl_disconnect()`, `simkl_sync_now()`, `simkl_update_list_status(...)`

## 4. Tauri v2 Capabilities & Security

- Keep `src-tauri/capabilities/default.json` minimal (core window defaults + explicit plugin permissions actually used).
- Perform remote repository HTTP fetches in Rust (`reqwest` with strict timeouts and `https://` scheme checks) rather than opening broad CORS or CSP exceptions in WebView2.
- Never execute shell strings; pass arguments directly as slices to `std::process::Command`.

## 5. Offline-First Local Storage, Secrets & `< 150 MB` RAM Budget

1. **Persistence Root:** Store state inside bundled SQLite (`rusqlite`, `WAL` mode + `FTS5`) at `app.path().app_data_dir()/winstream.db` (or beside `winstream.exe` in portable `.zip` mode when a portable marker is present).
2. **State Partitioning:** Persist repositories, `media_items`, `media_items_fts`, `episodes`, `stream_sources`, `favorites`, `watch_history` (with position/duration), `simkl_list_items`, offline `sync_queue`, and `app_settings`.
3. **OAuth Secret Isolation:** Store Simkl OAuth tokens strictly in **Windows Credential Manager** via the `keyring` crate—never in SQLite or JSON files.
4. **WebView2 Memory Discipline (`< 150 MB` idle RAM):**
   - Never mount `<video>`, `hls.js`, `dash.js`, or WebRTC decoders inside the WebView—playback always delegates to external `mpv`.
   - Query catalog slices via SQLite FTS5 rather than holding huge unindexed blobs in React state.
   - Use CSS `aspect-ratio` containers + `loading="lazy"` + `decoding="async"` on thumbnails instead of preloading offscreen bitmaps.
   - Avoid heavy UI component suites or redundant runtime dependencies.

## 6. Windows Verification Commands

On Windows PowerShell where script execution policies disable `npm.ps1`, run `.cmd` shims explicitly:

```powershell
npx.cmd tsc --noEmit
npm.cmd run build
Push-Location src-tauri; cargo check; Pop-Location
```

For full runtime smoke verification:
```powershell
npm.cmd run tauri dev
```
Confirm zero TypeScript diagnostics, zero Vite bundle errors, zero Cargo warnings, and zero WebView2 console errors or unhandled promise rejections.
