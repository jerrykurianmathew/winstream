# WinStream — Project Rules & Engineering Charter

**WinStream** is a lightweight native Windows desktop media application (CloudStream-style alternative without Android emulation) for browsing, searching, managing JSON/script plugin repositories, tracking watch history, and playing HLS/MP4 streams natively via `mpv` with hardware acceleration.

## Committed Stack & Architecture

- **Desktop Runtime & UI:** **Tauri v2** (Rust backend) + **React** + **TypeScript (strict)** + **Tailwind CSS**.
- **Video Engine:** Built-in CloudStream-style in-app player (`hls.js` + hardware `<video>` + local Rust header/CORS/SRT proxy, destroyed strictly on exit to keep idle RAM `< 150 MB`) with 1-click **Open in `mpv`** fallback (`--hwdec=auto-safe`, `--cache=yes`, `--demuxer-max-bytes=50MiB`, `--force-window=immediate`, Named Pipe IPC) for exotic codecs/MKV.
- **Persistence, Tracking & Performance:** Offline-first bundled SQLite (`rusqlite`, WAL + FTS5) inside Tauri `app_data_dir()` for repositories, catalog, favorites, watch progress, and Simkl list/queue cache, plus Windows Credential Manager (`keyring`) for Simkl OAuth tokens. Two-way Simkl sync & scrobbling live behind a `TrackerProvider` trait. Target **< 150 MB** idle RAM.
- **Distribution & Windows Toolchain Note:** Package for Windows 10/11 x64 via NSIS Installer (`.exe`) and Portable Archive (`.zip`). On Windows PowerShell environments where script execution policies block `npm.ps1`, invoke `npm.cmd` and `npx.cmd` (or `cmd /c npm ...`) rather than bare `npm`/`npx`.

## Non-Negotiable Engineering Rules

1. **Check before coding:** Read `package.json`, `Cargo.toml`, `src-tauri/tauri.conf.json`, and existing workspace files first. Query **Context7** for exact Tauri v2, React, Tailwind, and Zod APIs instead of guessing from memory.
2. **Zero AI slop / Zero hallucinations:** No `// TODO` stubs, no dead buttons, no mock-only handlers, and no invented streaming URLs or fake APIs. Every interactive control must connect to real state and working logic. Ship with live-verified public HLS test streams only.
3. **Plan → Implement → Verify:** Outline folder structure and dependencies before coding, build incrementally in small single-purpose modules, and verify every change with `npx.cmd tsc --noEmit`, `npm.cmd run build`, and `cargo check` (`src-tauri/`) with zero errors or warnings.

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
