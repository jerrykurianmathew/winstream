# WinStream — Project Rules & Engineering Charter

**WinStream** is a lightweight native cross-platform media application (Windows x64, Android ARM64, plus macOS/iOS CI builds) for browsing, searching, managing JSON/Mangayomi JS extensions, syncing profiles/playlists/watch progress, tracking via Simkl, and playing HLS/MP4 streams via the built-in player, Android ExoPlayer, or native `mpv`.

## Committed Stack & Architecture

- **Desktop/Mobile Runtime & UI:** **Tauri v2** (Rust backend) + **React 19** + **TypeScript (strict)** + **Tailwind CSS v4** (`Ctrl+K` unified Command Palette, `ErrorBoundary` isolation, split `ToastContext`, `.card-auto`/`.rail-auto` lazy rendering).
- **Video Engine:** Built-in in-app player (`hls.js/dist/hls.light.min.mjs` + hardware `<video>` + local Rust SSRF-hardened header/CORS/SRT proxy, destroyed on exit) with 1-click **Open in `mpv`** fallback on desktop (`--hwdec=auto-safe`, `--cache=yes`, `--demuxer-max-bytes=50MiB`, `--force-window=immediate`, Named Pipe IPC) and **Media3 ExoPlayer** (`PlayerActivity.kt` with PiP, gestures, Skip Intro/Outro, subtitle sizing) on Android.
- **Extensions & Providers:** Configurable REST providers (`providers.local.json` / env) + sandboxed **Mangayomi JS extension engine** (`src-tauri/src/extensions/`, `rquickjs 0.15` + `scraper 0.29` + AES/HMAC crypto + persistent per-extension cookies + TTL cache + atomic `.bak` rollback + repo health check + Cloudflare cookie/UA overrides).
- **Persistence, Tracking & Sync:** Offline-first bundled SQLite (`rusqlite`, split under `src-tauri/src/storage/`, WAL + `synchronous=NORMAL` + `busy_timeout=5000` + FTS5 + indices) inside `app_data_dir()`, OS Keychain/Credential Manager (`keyring` on Windows & macOS) or AES-256-CBC+HMAC-SHA256 encrypted `secrets.json` elsewhere. Two-way **Simkl** sync & scrobbling behind `TrackerProvider`, plus offline-first multi-device profile/playlist/watch-progress/extension-repo sync via `https://winstreamauth.pitchin.in`. Target **< 150 MB** idle RAM.
- **Distribution & Windows Toolchain Note:** Package for Windows 10/11 x64 via NSIS Installer (`.exe`), Android ARM64 APK (`scripts/build-android.ps1` with LLVM `bindgen`), and macOS DMG / unsigned iOS IPA via `.github/workflows/build.yml`. On Windows PowerShell environments where script execution policies block `npm.ps1`, invoke `npm.cmd` and `npx.cmd` rather than bare `npm`/`npx`.

## Non-Negotiable Engineering Rules

1. **Check before coding:** Read `package.json`, `Cargo.toml`, `src-tauri/tauri.conf.json`, and existing workspace files first. Query **Context7** for exact Tauri v2, React, Tailwind, and Zod APIs instead of guessing from memory.
2. **Zero AI slop / Zero hallucinations:** No `// TODO` stubs, no dead buttons, no mock-only handlers, and no invented streaming URLs or fake APIs. Every interactive control must connect to real state and working logic.
3. **Plan → Implement → Verify:** Outline folder structure and dependencies before coding, build incrementally in small single-purpose modules, and verify every change with `npm.cmd run typecheck`, `npm.cmd run lint`, `npm.cmd test`, `npm.cmd run build`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`.

## Workspace Rules & Guides

### Rules (`.agents/rules/`)
- [Architecture & Stack Rules](./.agents/rules/architecture-and-stack.md) — Module boundaries, strict TypeScript/Rust IPC contracts, `mpv` spawning, and offline storage.
- [Workflow & Quality Rules](./.agents/rules/workflow-and-quality.md) — Verification gates, root-cause debugging, zero-placeholder policy, and deliverables checklist.
- [UI & Design Rules](./.agents/rules/ui-and-design.md) — Obsidian dark palette, layout anatomy, responsive poster grid, states, and performance constraints.

### Project Skills (`.agents/skills/`)
- [winstream-tauri-architecture](./.agents/skills/winstream-tauri-architecture/SKILL.md) — Folder layout, Tauri v2 commands/capabilities, local persistence, and `< 150 MB` RAM patterns.
- [winstream-mpv-player](./.agents/skills/winstream-mpv-player/SKILL.md) — Windows `mpv` detection, detached hwdec launch, Named Pipe JSON IPC progress/resume, headers/subtitles, missing-`mpv` dialog (`winget install mpv`), and watch history recording.
- [winstream-plugin-repos](./.agents/skills/winstream-plugin-repos/SKILL.md) — Plugin repository JSON schema (movies/series/live, sources, headers, subtitles, externalIds), Zod/Serde validation, lifecycle management, and verified public HLS demo streams.
- [winstream-simkl-sync](./.agents/skills/winstream-simkl-sync/SKILL.md) — `TrackerProvider` trait, Simkl AUTH V2 Device/PIN login, `keyring` token storage, delta list sync, `mpv` scrobbling, and offline queue retries.
- [winstream-ui-design](./.agents/skills/winstream-ui-design/SKILL.md) — UI component assembly checklist, 6-view shell, Detail Drawer, debounced filtering, lazy aspect-locked cards, skeletons, empty states, and toasts.

### Specifications & Design Standards (`docs/`)
- [Software Requirements Specification (SRS)](./docs/SRS.md) — Complete V1 functional, schema, SQLite, IPC, Simkl, security, and verification specification.
- [Design Standards](./docs/design/DESIGN_STANDARDS.md) — Visual philosophy, contrast, typography, desktop layout, accessibility, and anti-patterns.
- [Design Tokens](./docs/design/TOKENS.md) — Color, typography, spacing, radii, elevation, z-index, and motion tokens + Tailwind CSS v4 `@theme`.
- [Component Blueprints](./docs/design/COMPONENTS.md) — Exact specs and state matrices for Sidebar, Top Bar, Poster Cards, Detail Drawer, Library, History, Plugins/Repos, Simkl/Missing `mpv` Dialogs, Skeletons, Empty States, and Toasts.
