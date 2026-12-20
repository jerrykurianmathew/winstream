---
name: winstream-mpv-player
description: >-
  Implements Windows mpv binary detection, hardware-accelerated detached child
  process launching, bidirectional Windows Named Pipe JSON IPC, header/subtitle
  sanitization, the missing-mpv setup dialog (winget install mpv), and automatic
  watch-history/Simkl progress tracking. Use when building or debugging video
  playback and history tracking in WinStream.
---

# WinStream Native `mpv` Player Integration

## 1. Windows `mpv` Detection Procedure

Resolve the `mpv` executable deterministically in `src-tauri/src/mpv.rs`:

1. **Custom Path Override:** If Settings includes a non-empty `custom_mpv_path`, check that exact path exists and is a file (`Path::is_file()`). Do not fall back silently to a broken custom path—return status indicating the custom path is invalid while still letting the user test `PATH`.
2. **`PATH` Lookup (Windows):** Iterate `std::env::var_os("PATH")` with `std::env::split_paths(...)`, probing for `mpv.exe` then `mpv.com` inside each directory (or use the `which` crate verified in `Cargo.toml`).
3. **Graceful Missing State:** If no executable is found, **never panic or crash**. Return `AppError::MpvNotFound { install_command: "winget install mpv".into(), searched_path }`.

## 2. Stream URL, Header & Subtitle Security

Before spawning `mpv`:

1. Parse and validate the stream URL (and any external subtitle URLs):
   - Allow ONLY `http://` or `https://` schemes (case-insensitive check after trimming).
   - Reject empty strings, `file://`, `javascript:`, `data:`, embedded NUL/control bytes (`\r`, `\n`, `\0`), or strings beginning with `-`.
2. Sanitize `--title` and optional HTTP headers (`Referer`, `User-Agent`, `Origin`): strip CR/LF/NUL characters, cap title length (e.g., 160 chars), and allowlist safe HTTP playback header names only.
3. Never invoke `cmd.exe /C` or PowerShell strings. Pass arguments via `std::process::Command::args([...])`.

## 3. Detached Hardware-Accelerated Spawn & Named Pipe IPC

Spawn `mpv` with hardware decoding flags, a unique Windows Named Pipe IPC server (`\\.\pipe\winstream-mpv-<session-id>`), optional `--start=<resume_secs>`, sanitized headers/subtitles, and Windows process-detachment flags:

```rust
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

let pipe_name = format!(r"\\.\pipe\winstream-mpv-{session_id}");
let mut args = vec![
    "--hwdec=auto-safe".to_string(),
    "--cache=yes".to_string(),
    "--demuxer-max-bytes=50MiB".to_string(),
    "--force-window=immediate".to_string(),
    format!("--input-ipc-server={pipe_name}"),
    format!("--title={safe_title}"),
];
if let Some(start_secs) = resume_start_secs {
    args.push(format!("--start={start_secs}"));
}
// Append sanitized --user-agent, --referrer, --http-header-fields, and --sub-file=... flags here
args.push("--".to_string());
args.push(validated_url);

let mut cmd = Command::new(&mpv_exe_path);
cmd.args(&args)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);

let child = cmd.spawn()?;
```

**Why each flag matters:**
- `--hwdec=auto-safe`: Uses safe Windows hardware decoding (D3D11VA/DXVA2) without breaking unsupported codecs.
- `--cache=yes` + `--demuxer-max-bytes=50MiB`: Smooths HLS/MP4 buffering while bounding `mpv` demuxer memory.
- `--force-window=immediate`: Opens the `mpv` window immediately instead of waiting for remote HLS playlist resolution, giving instant user feedback.
- `--input-ipc-server=...`: Opens a JSON IPC pipe so Rust can observe `time-pos`, `duration`, `pause`, and `eof-reached` asynchronously without polling the OS window.
- `--start=<secs>`: Resumes unfinished items seamlessly at the last persisted timestamp (`>= 10s` and `< 95%`).
- `--`: Prevents a URL path from ever being interpreted as an `mpv` option.
- `DETACHED_PROCESS | CREATE_NO_WINDOW` + null stdio: Ensures zero console flash and lets `mpv` continue playing independently without tying up WinStream's UI thread or leaking pipe handles.

## 4. Bidirectional Named Pipe Listener & Scrobble Triggers

Immediately after spawning `mpv`, spawn an async Tokio task in Rust to connect to `\\.\pipe\winstream-mpv-<session-id>` (with brief retry backoff while `mpv` initializes its pipe):
1. Send JSON IPC `observe_property` commands for `time-pos`, `duration`, `pause`, and `eof-reached`.
2. Throttle SQLite `watch_history` updates (`position_secs`, `duration_secs`) every `5 seconds`, and flush immediately on `pause`, `eof-reached`, or pipe disconnect.
3. Emit `mpv://progress` and `mpv://ended` Tauri events so UI progress bars update live.
4. Forward lifecycle events (`start`, `pause`, `resume`, `stop` + completion check against configurable threshold default `85%`) to `TrackerProvider` (see [winstream-simkl-sync](../winstream-simkl-sync/SKILL.md)).

## 5. Missing `mpv` Setup Dialog Flow

When `launch_mpv` or `check_mpv_status` reports `MpvNotFound`:

1. Open the non-blocking **Missing `mpv` Setup Dialog** (`MpvSetupDialog.tsx`) — never use `window.alert()`.
2. Display:
   - Clear explanation that WinStream delegates hardware-accelerated playback to `mpv`.
   - Copyable terminal command block: `winget install mpv` with a working one-click **Copy** button (confirming via toast or button state).
   - Optional custom executable path field (e.g., `C:\Tools\mpv\mpv.exe`) saved to Settings.
   - **Re-check `mpv`** button that calls `check_mpv_status` and updates status immediately.
3. Also surface subtle `mpv Ready` / `mpv Missing` status in the sidebar footer so users can fix setup proactively before clicking Play.

## 6. Watch History Recording & Exact Resume

Only record watch history **after** `launch_mpv` succeeds (never pollute history if `mpv` failed or was missing):

1. Upsert in SQLite `watch_history` by `(plugin_id, item_id, episode_key)` so re-playing moves the item to the top instead of creating duplicates.
2. Store: `id`, `pluginId`, `itemId`, `episodeKey`, `title`, `episodeTitle`, `streamUrl`, `streamType`, `quality`, `category`, `posterUrl`, `positionSecs`, `durationSecs`, `completed`, `playedAt` (ISO 8601 UTC timestamp).
3. Update `positionSecs` and `durationSecs` via Named Pipe IPC telemetry and mark `completed = true` when `(positionSecs / durationSecs) >= scrobbleThreshold` (default `0.85`).
4. On **Continue Watching** and **History**:
   - Render progress bar and formatted timestamp (`tabular-nums`).
   - Provide one-click **Resume** (launches `mpv` with `--start=<positionSecs>` when unfinished).
   - Provide individual entry removal and **Clear History** (with inline confirmation, not `window.confirm`).

## 7. Verification Checklist

1. **Missing `mpv` path test:** Temporarily omit `mpv` from `PATH` (or test on a system without `mpv`), click **Play** on any card, and confirm the app does not crash and displays the `winget install mpv` dialog.
2. **Valid launch & IPC test:** With `mpv.exe` available (or configured via custom path), click **Play** on Big Buck Bunny HLS (`https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8`), verify `mpv` opens detached without a console window, seek forward, close `mpv`, and confirm `watch_history` saves the updated `positionSecs` and `durationSecs`.
3. **Resume & restart persistence test:** Restart WinStream, verify watch history and progress bar persist in SQLite, and click **Resume** to verify `mpv` launches with `--start=<positionSecs>`.
