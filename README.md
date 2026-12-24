<div align="center">

# WinStream

**A lightweight, native cross-platform media hub built with Tauri v2, Rust, and React.**

Browse, search, manage JSON & Mangayomi JS extensions, sync profiles and watch progress across devices, track via Simkl, and play HLS/MP4 streams with the built-in player, Android ExoPlayer, or native `mpv`.

[![Build & Release](https://github.com/jerrykurianmathew/winstream/actions/workflows/build.yml/badge.svg)](https://github.com/jerrykurianmathew/winstream/actions/workflows/build.yml)
[![Latest Release](https://img.shields.io/github/v/release/jerrykurianmathew/winstream?color=6366f1)](https://github.com/jerrykurianmathew/winstream/releases/latest)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Android%20%7C%20macOS%20%7C%20iOS-27272a)

</div>

---

## Highlights

- **Lightweight & Native:** Tauri v2 + Rust backend + React 19 + strict TypeScript + Tailwind CSS v4 (targeting **< 150 MB** idle RAM on desktop).
- **Cross-Platform Builds:**
  - **Windows x64** — NSIS installer (`.exe`) with built-in player + embedded/external `mpv` Named Pipe IPC.
  - **Android ARM64** — APK (`.apk`) with native **Media3 ExoPlayer** (`PiP`, brightness/volume gestures, Skip Intro/Outro, subtitle sizing).
  - **macOS & iOS** — DMG and unsigned sideloadable IPA built via GitHub Actions CI.
- **Unified Search & `Ctrl+K` Command Palette:** Search across your local SQLite FTS5 catalog, configurable REST providers, and enabled Mangayomi JS extensions simultaneously (`All Sources`), with incremental results as each source responds.
- **Sandboxed Mangayomi JS Extensions:** Execute `anime_index.json` extensions locally inside **`rquickjs 0.15`** + **`scraper 0.29`** with:
  - `Client`, `Document`/`Element`, `SharedPreferences`, `URL`/`URLSearchParams`, `Crypto` (MD5/SHA-256/HMAC/AES-CBC/CryptoJS), and `unpackJs`.
  - Parallel repo fetching with offline `catalog_cache.json` fallback and per-repo connection testing.
  - Persistent per-extension cookie jars, TTL caching, atomic `.tmp` script installs with `.bak` 1-click rollback, SHA-256 tracking, enable/disable toggle, and manual Cloudflare cookie / `User-Agent` overrides.
- **Flexible Video Playback:**
  - Built-in in-app player powered by `hls.js/light` + hardware `<video>` + SSRF-hardened local Rust header/CORS/SRT proxy, destroyed cleanly on exit.
  - Cancellable **5-second Up Next** auto-play countdown and **Resume** progress tracking.
  - 1-click **Open in `mpv`** handoff on Windows (`--hwdec=auto-safe`, `--cache=yes`, `--demuxer-max-bytes=50MiB`).
- **Two-Way Simkl Tracking:** Device/PIN OAuth login, delta list sync, real-time scrobbling, Cinemeta/AniSkip metadata enrichment, and offline retry queue behind a `TrackerProvider` trait.
- **Offline-First Multi-Device Sync:** Optional profile, playlist, exact **Continue Watching** timestamp, and extension repository sync backed by a self-hostable PHP/MySQL API (see [docs/SYNC_PROGRESS_SERVER.md](docs/SYNC_PROGRESS_SERVER.md)).
- **Offline Downloads:** Concurrent MP4 and VOD HLS (`.m3u8`) downloader (`Semaphore(2)` cap) with exponential-backoff retries, pause/resume, crash recovery on startup, and local proxy playback.
- **Security & Performance:** Strict Tauri CSP, SSRF IP & redirect blocking, scoped local proxy CORS, OS Credential Manager / Keychain (`keyring` on Windows & macOS) or AES-256-CBC + HMAC-SHA256 encrypted `secrets.json` elsewhere, SQLite WAL + `synchronous=NORMAL` + `busy_timeout=5000` + FTS5 indices, React `ErrorBoundary` isolation, split `ToastContext`, and `content-visibility: auto` lazy card rendering.

---

## Downloads

Pre-built binaries are published on the [GitHub Releases](https://github.com/jerrykurianmathew/winstream/releases/latest) page:

| Platform | Artifact | Notes |
| :--- | :--- | :--- |
| **Windows 10/11 (x64)** | `WinStream_<ver>_x64-setup.exe` | Optional external `mpv`: `winget install --id shinchiro.mpv -e` |
| **Android (ARM64)** | `WinStream-android-arm64.apk` | Phone, tablet & Android TV (min SDK 24) |
| **macOS** | `WinStream_<ver>_*.dmg` | Built via GitHub Actions |
| **iOS (Unsigned)** | `WinStream-ios-unsigned.ipa` | Sideload via AltStore / SideStore / Sideloadly |

---

## Architecture Overview

```text
├── src/                        # React 19 + TypeScript (strict) + Tailwind CSS v4
│   ├── components/             # Player overlays, CommandPalette (Ctrl+K), ErrorBoundary, detail panels
│   ├── views/                  # Browse, Search, Library, History, Extensions, Plugins, Settings
│   ├── store/                  # ToastContext (isolated), useAppStore, useSyncStore
│   ├── lib/                    # Sync helpers, formatters, languages, Vitest unit tests
│   └── types/                  # Strict TS IPC contracts
├── src-tauri/src/              # Tauri v2 Rust backend
│   ├── extensions/             # rquickjs sandbox, scraper DOM, crypto/unpack, cookie jar, manager
│   ├── player/                 # Windows mpv launcher + Named Pipe IPC + embedded HUD backend
│   ├── providers/              # Configurable pure-Rust REST provider engine (multi-host + HMAC)
│   ├── storage/                # Modular SQLite (WAL, FTS5, indices, sync & download tables)
│   ├── tracker/                # TrackerProvider trait + Simkl OAuth V2 sync/scrobbling
│   ├── downloads.rs            # MP4 & VOD HLS offline download manager with retries
│   ├── proxy.rs                # Loopback HTTP proxy (headers, CORS, SRT→WebVTT, local files)
│   ├── secrets.rs              # OS keyring (Windows/macOS) + encrypted secrets.json (Android/Linux)
│   └── sync.rs                 # Multi-device profiles, playlists & watch progress sync client
├── android-native/             # Media3 ExoPlayer Kotlin bridge & layouts
├── scripts/                    # Android patch & build scripts
└── docs/                       # SRS, design tokens/specs, Android & sync server guides
```

---

## Getting Started (Development)

### Prerequisites
- **Node.js** 20+ and **npm**
- **Rust** stable toolchain (`rustup`)
- **Tauri v2 prerequisites** for your OS ([Windows WebView2 / MSVC Build Tools, Linux WebKitGTK, or macOS Xcode](https://v2.tauri.app/start/prerequisites/))
- *(Optional, desktop)* **[`mpv`](https://mpv.io/)** for external/embedded playback:
  ```powershell
  winget install --id shinchiro.mpv -e
  ```
- *(Optional, Android)* **JDK 17**, **Android SDK + NDK 27**, and **LLVM** (`libclang.dll` for `rquickjs-sys` `bindgen` on Android) — see [docs/ANDROID_BUILD.md](docs/ANDROID_BUILD.md).

### Install & Run Locally

> On Windows PowerShell where script execution policies block `npm.ps1`, use `npm.cmd` and `npx.cmd`.

```bash
git clone https://github.com/jerrykurianmathew/winstream.git
cd winstream
npm install

# Run desktop app in development mode
npm run tauri dev
```

### Verification & Tests

```bash
npm run typecheck
npm run lint
npm test
npm run build

cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
```

### Building Release Binaries

```powershell
# Windows x64 NSIS installer (.exe)
npm.cmd run tauri build

# Android ARM64 APK (.apk) -> dist-android/WinStream-android-arm64.apk
powershell -ExecutionPolicy Bypass -File scripts/build-android.ps1
```

macOS (`.dmg`) and unsigned iOS (`.ipa`) builds run via `.github/workflows/build.yml` on `v*` tag pushes or manual `workflow_dispatch`.

---

## Configuration & Extensions

- **Mangayomi JS Extensions:** Open **Extensions → Repositories** and paste any compatible `anime_index.json` repository URL, then install, toggle, configure preferences/cookies, or roll back extensions directly inside the app.
- **Native REST Providers (`providers.json`):** Configure custom GET/POST JSON APIs with multi-host failover, dot-path mappings, dynamic header templates, and optional HMAC signing. See [PROVIDERS.md](PROVIDERS.md).
- **Self-Hosted Multi-Device Sync:** Deploy the lightweight PHP/MySQL backend documented in [docs/SYNC_PROGRESS_SERVER.md](docs/SYNC_PROGRESS_SERVER.md) (includes rate limiting, token revocation, 180-day expiry, and tombstone pruning).
- **Secrets Hygiene:** Keep `.env.local`, `providers.local.json`, keystores, and built `.exe`/`.apk` artifacts untracked — they are ignored by `.gitignore`.

---

## Documentation

- [Native Providers Schema (`PROVIDERS.md`)](PROVIDERS.md)
- [Android Build Guide (`docs/ANDROID_BUILD.md`)](docs/ANDROID_BUILD.md)
- [Sync & Watch Progress Server (`docs/SYNC_PROGRESS_SERVER.md`)](docs/SYNC_PROGRESS_SERVER.md)
- [Architecture & Engineering Charter (`AGENTS.md`)](AGENTS.md)
- [Software Requirements Specification (`docs/SRS.md`)](docs/SRS.md)
- [Design Standards & Tokens (`docs/design/`)](docs/design/DESIGN_STANDARDS.md)

---

## Disclaimer

WinStream is a media player and catalog management client only. It does **not** host, bundle, distribute, or provide copyrighted media content. Users are solely responsible for any repositories, providers, or third-party extensions they choose to add and for complying with applicable laws in their jurisdiction.
