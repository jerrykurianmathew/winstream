---
name: winstream-simkl-sync
description: >-
  Implements WinStream two-way Simkl synchronization, AUTH V2 Device/PIN login,
  Windows Credential Manager token storage, delta list caching, real-time mpv
  scrobbling, and offline sync queueing behind a TrackerProvider trait. Use when
  building or debugging Simkl integration, Library sync, or scrobble tracking.
---

# WinStream Simkl Two-Way Sync & Scrobbling

Read [docs/SRS.md](../../../docs/SRS.md) (Sections 3.6, 3.7, 4.2, and 4.3) and verify live endpoint schemas at `https://api.simkl.org` before modifying Rust tracker code.

## 1. `TrackerProvider` Trait Abstraction

Isolate tracking logic behind a clean async Rust trait in `src-tauri/src/tracker/mod.rs` so future providers (`AniList`, `Trakt`) can be added without modifying UI or `mpv` code:

```rust
#[async_trait::async_trait]
pub trait TrackerProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    async fn is_authenticated(&self) -> Result<bool, AppError>;
    async fn sync_lists(&self, db: &Database) -> Result<SyncSummary, AppError>;
    async fn scrobble(&self, event: ScrobbleEvent) -> Result<(), AppError>;
    async fn update_status(&self, ids: &ExternalIds, status: ListStatus) -> Result<(), AppError>;
    async fn disconnect(&self) -> Result<(), AppError>;
}
```

## 2. Simkl API v2 Headers, Auth & Keyring Security

1. **Base URL:** `https://api.simkl.com`
2. **Required Query Params & Headers on Every Call:**
   - Query params: `?client_id=<SIMKL_CLIENT_ID>&app-name=WinStream&app-version=<CARGO_PKG_VERSION>`
   - Headers: `Content-Type: application/json`, `User-Agent: WinStream/<CARGO_PKG_VERSION>`, and `Authorization: Bearer <access_token>` for authenticated calls.
3. **Device / PIN Flow (`SimklConnectModal.tsx`):**
   - Start: `POST /oauth2/device` -> returns `device_code`, `user_code`, `verification_url` (`https://simkl.com/pin`), `expires_in`, `interval`.
   - Poll: `POST /oauth2/token` at the returned `interval` (backing off respectfully on slow-down responses) until `access_token` is issued or expired.
   - Revoke on sign-out: `POST /oauth2/revoke` and delete secret from Windows Credential Manager.
4. **Secure Token Storage (`keyring` crate):**
   - Store and read `access_token` exclusively in **Windows Credential Manager** (`Entry::new("WinStream", "simkl_oauth")`).
   - Never persist tokens in SQLite (`winstream.db`), JSON config files, `localStorage`, or debug logs.
   - Never hardcode `client_secret` in frontend code or commit user tokens. Load `SIMKL_CLIENT_ID` via build/runtime environment configuration.

## 3. Delta Sync & Offline SQLite Cache

1. **Timestamp Gate:** Call `GET /sync/activities` and compare timestamps per category (`movies`, `shows`, `anime`) against the last cached snapshot stored in `app_settings` (`last_simkl_activities`). Skip unchanged buckets.
2. **Incremental Pull:** For changed buckets, call `GET /sync/all-items/{type}/{status}?extended=full&date_from=<iso_timestamp>` across `movies`, `shows`, and `anime` (verify exact status parameter slugs against `https://api.simkl.org` before implementation).
3. **Local Persistence:** Upsert results into SQLite `simkl_list_items` so the **Library** view works instantaneously offline.
4. **Emit UI Event:** Emit `simkl://sync-status` (`idle` / `syncing` / `error` / `offline`, `lastSyncedAt`, `queuedCount`) whenever sync state changes.

## 4. Real-Time Scrobbling From `mpv` Named Pipe IPC

1. **Match Gate:** Before scrobbling a played item, resolve `ExternalIds` in strict priority order:
   `simklId` -> `imdbId` -> `tmdbId` -> `malId` -> normalized `title + year` lookup (when exact). If an item lacks usable identifiers (e.g., synthetic test feeds like Apple BipBop), skip scrobbling quietly without erroring.
2. **Session Lifecycle:**
   - **Start:** Send `POST /scrobble/start` with `progress` percentage (`0`–`100`) and episode info (`season`, `episode`) if `series`.
   - **Pause / Unpause:** Observe `pause` changes on the `mpv` Named Pipe; call `POST /scrobble/pause` on pause and `POST /scrobble/start` on resume.
   - **Stop & Completion:** On `eof-reached` or pipe close, compute `progress_pct = (position_secs / duration_secs) * 100.0`:
     - Send `POST /scrobble/stop` with final `progress_pct`.
     - If `progress_pct >= settings.scrobble_threshold` (default **`85%`**; Simkl server-side auto-completes at `>= 80%`), mark `watch_history.completed = 1` in SQLite and ensure history sync via `POST /sync/history` if needed.

## 5. Offline Mutation Queue (`sync_queue`)

- Whenever `/scrobble/stop`, `/sync/history`, or a Library status update fails because the user is offline or receives a transient `429`/`5xx` HTTP error:
  1. Insert the mutation into SQLite `sync_queue` (`provider`, `action_type`, `payload_json`, `attempts`, `next_retry_at`).
  2. Never discard user progress or block `mpv` playback.
  3. Flush `sync_queue` automatically at the start of `simkl_sync_now` and on startup reconnect using exponential backoff.

## 6. Verification Checklist

1. PIN flow displays `user_code` + `simkl.com/pin`, polls cleanly, stores token in Windows Credential Manager (absent from `winstream.db`), and revokes cleanly on disconnect.
2. Library lists load offline from SQLite cache and cross-match to enabled repository streams via ID hierarchy.
3. Playing a matched item past `85%` triggers `/scrobble/start` -> `/scrobble/stop`, marks completed locally, and updates Simkl.
4. Disconnecting network during a Library status update queues the mutation in `sync_queue` and replays it on reconnect.
