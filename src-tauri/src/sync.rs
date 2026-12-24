use crate::commands::AppState;
use crate::diagnostics::{log_error, log_info};
use crate::models::SyncProgressItem;
use crate::secrets::{SecretStore, SYNC_TOKEN_KEY};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

const SYNC_API_BASE: &str = "https://winstreamauth.pitchin.in";
const SESSION_FILENAME: &str = "sync_session.json";
const MAX_ERROR_SNIPPET_CHARS: usize = 240;
pub const SESSION_EXPIRED_PREFIX: &str = "SESSION_EXPIRED: ";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncSession {
    pub user_id: i64,
    pub email: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
    pub active_profile_id: Option<String>,
    pub last_synced_at: i64,
    #[serde(default)]
    pub last_progress_synced_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncProfile {
    pub id: String,
    pub name: String,
    pub avatar_color: String,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncPlaylistItem {
    pub id: String,
    pub profile_id: String,
    pub playlist_name: String,
    pub provider_id: String,
    pub media_id: String,
    pub title: String,
    pub poster_url: Option<String>,
    pub media_type: String,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncResponse {
    pub server_time: i64,
    pub changes: Vec<SyncPlaylistItem>,
}

#[derive(Debug, Serialize)]
struct AuthRequest<'a> {
    email: &'a str,
    password: &'a str,
    device_name: &'a str,
}

#[derive(Debug, Deserialize)]
struct AuthResponse {
    user_id: i64,
    token: String,
}

#[derive(Debug, Deserialize)]
struct ProfilesResponse {
    profiles: Vec<SyncProfile>,
}

#[derive(Debug, Deserialize)]
struct UpsertProfileResponse {
    #[allow(dead_code)]
    ok: bool,
    server_time: i64,
}

#[derive(Debug, Serialize)]
struct SyncRequest<'a> {
    profile_id: &'a str,
    last_synced_at: i64,
    changes: &'a [SyncPlaylistItem],
}

#[derive(Debug, Serialize)]
struct ProgressSyncRequest<'a> {
    profile_id: &'a str,
    last_synced_at: i64,
    changes: &'a [SyncProgressItem],
}

#[derive(Debug, Deserialize)]
struct ProgressSyncResponse {
    server_time: i64,
    changes: Vec<SyncProgressItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProgressSyncSummary {
    pub supported: bool,
    pub pushed: usize,
    pub pulled: usize,
    pub server_time: i64,
}

fn http_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    match CLIENT.get_or_init(|| {
        Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|e| format!("Failed to initialize sync HTTP client: {e}"))
    }) {
        Ok(client) => Ok(client),
        Err(err) => Err(err.clone()),
    }
}

fn session_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app_data_dir: {e}"))?;
    Ok(dir.join(SESSION_FILENAME))
}

pub(crate) fn read_session_from_path(path: &Path) -> Result<Option<SyncSession>, String> {
    match std::fs::read_to_string(path) {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let session = serde_json::from_str::<SyncSession>(trimmed)
                .map_err(|e| format!("Failed to parse sync session file: {e}"))?;
            Ok(Some(session))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("Failed to read sync session file: {err}")),
    }
}

pub(crate) fn write_session_to_path(path: &Path, session: &SyncSession) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create app data directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(session)
        .map_err(|e| format!("Failed to serialize sync session: {e}"))?;

    let tmp_path = path.with_extension("json.tmp");
    if std::fs::write(&tmp_path, json.as_bytes()).is_ok() {
        if std::fs::rename(&tmp_path, path).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&tmp_path);
    }

    std::fs::write(path, json.as_bytes())
        .map_err(|e| format!("Failed to write sync session file: {e}"))
}

pub(crate) fn delete_session_at_path(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed to remove sync session file: {err}")),
    }
}

fn redacted_session(session: &SyncSession) -> SyncSession {
    SyncSession {
        token: String::new(),
        ..session.clone()
    }
}

fn persist_session_metadata(path: &Path, session: &SyncSession) -> Result<(), String> {
    write_session_to_path(path, &redacted_session(session))
}

fn require_session(app: &AppHandle, secrets: &dyn SecretStore) -> Result<(PathBuf, SyncSession), String> {
    let path = session_path(app)?;
    let mut session = read_session_from_path(&path)?
        .ok_or_else(|| "Not signed in to WinStream Sync".to_string())?;

    if let Ok(Some(stored_token)) = secrets.get_secret(SYNC_TOKEN_KEY) {
        if !stored_token.trim().is_empty() {
            if !session.token.is_empty() {
                // Scrub any legacy plaintext token left on disk
                let _ = persist_session_metadata(&path, &session);
            }
            session.token = stored_token;
            return Ok((path, session));
        }
    }

    if !session.token.trim().is_empty() {
        // Migrate legacy plaintext token into SecretStore and scrub sync_session.json
        secrets
            .set_secret(SYNC_TOKEN_KEY, session.token.trim())
            .map_err(|e| format!("Failed to secure sync token: {e}"))?;
        let _ = persist_session_metadata(&path, &session);
        return Ok((path, session));
    }

    Err(format!(
        "{SESSION_EXPIRED_PREFIX}Session token missing — sign in again"
    ))
}

fn extract_api_error(status: reqwest::StatusCode, body: &str) -> String {
    let raw_msg = if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        ["error", "message", "detail"]
            .into_iter()
            .find_map(|key| {
                value
                    .get(key)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
    } else {
        None
    };

    let base = match raw_msg {
        Some(msg) => msg,
        None => {
            let trimmed = body.trim();
            if trimmed.is_empty() {
                format!("Sync server returned HTTP {}", status.as_u16())
            } else {
                let snippet: String = trimmed.chars().take(MAX_ERROR_SNIPPET_CHARS).collect();
                format!("Sync server returned HTTP {}: {snippet}", status.as_u16())
            }
        }
    };

    if status == reqwest::StatusCode::UNAUTHORIZED {
        format!("{SESSION_EXPIRED_PREFIX}{base}")
    } else {
        base
    }
}

#[tauri::command]
pub fn sync_get_session(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<SyncSession>, String> {
    let path = session_path(&app)?;
    let Some(mut session) = read_session_from_path(&path)? else {
        return Ok(None);
    };

    let has_secret_token = state
        .secrets
        .get_secret(SYNC_TOKEN_KEY)
        .ok()
        .flatten()
        .is_some_and(|t| !t.trim().is_empty());

    if !has_secret_token && !session.token.trim().is_empty() {
        state
            .secrets
            .set_secret(SYNC_TOKEN_KEY, session.token.trim())
            .map_err(|e| format!("Failed to migrate sync token to SecretStore: {e}"))?;
        let _ = persist_session_metadata(&path, &session);
    } else if !has_secret_token {
        return Ok(None);
    } else if !session.token.is_empty() {
        let _ = persist_session_metadata(&path, &session);
    }

    session.token.clear();
    Ok(Some(session))
}

#[tauri::command]
pub async fn sync_logout(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let path = session_path(&app)?;
    if let Ok(Some(token)) = state.secrets.get_secret(SYNC_TOKEN_KEY) {
        let trimmed = token.trim().to_string();
        if !trimmed.is_empty() {
            if let Ok(client) = http_client() {
                let _ = client
                    .post(format!("{SYNC_API_BASE}/auth/logout"))
                    .bearer_auth(&trimmed)
                    .send()
                    .await;
            }
        }
    }
    let _ = state.secrets.delete_secret(SYNC_TOKEN_KEY);
    let _ = state.db.replace_sync_profiles(&[]);
    delete_session_at_path(&path)
}

#[tauri::command]
pub async fn sync_auth(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: String,
    email: String,
    password: String,
    device_name: String,
) -> Result<SyncSession, String> {
    let endpoint = match mode.trim() {
        "login" => "/auth/login",
        "register" => "/auth/register",
        other => {
            return Err(format!(
                "Invalid auth mode '{other}' (expected 'login' or 'register')"
            ));
        }
    };

    let clean_email = email.trim();
    if clean_email.is_empty() || password.is_empty() {
        return Err("Email and password are required".to_string());
    }

    let url = format!("{SYNC_API_BASE}{endpoint}");
    let client = http_client()?;
    let resp = client
        .post(&url)
        .json(&AuthRequest {
            email: clean_email,
            password: &password,
            device_name: device_name.trim(),
        })
        .send()
        .await
        .map_err(|e| format!("Network error contacting sync server: {e}"))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read sync auth response: {e}"))?;

    if !status.is_success() {
        return Err(extract_api_error(status, &body));
    }

    let parsed: AuthResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Invalid sync auth response JSON: {e}"))?;

    state
        .secrets
        .set_secret(SYNC_TOKEN_KEY, &parsed.token)
        .map_err(|e| format!("Failed to store sync token securely: {e}"))?;

    let session = SyncSession {
        user_id: parsed.user_id,
        email: clean_email.to_string(),
        token: String::new(),
        active_profile_id: None,
        last_synced_at: 0,
        last_progress_synced_at: 0,
    };

    let path = session_path(&app)?;
    persist_session_metadata(&path, &session)?;
    Ok(session)
}

#[tauri::command]
pub async fn sync_get_profiles(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<SyncProfile>, String> {
    let (_path, session) = require_session(&app, state.secrets.as_ref())?;
    let url = format!("{SYNC_API_BASE}/profiles");
    let client = http_client()?;

    let resp = client
        .get(&url)
        .bearer_auth(&session.token)
        .send()
        .await
        .map_err(|e| format!("Network error fetching profiles: {e}"))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read profiles response: {e}"))?;

    if !status.is_success() {
        return Err(extract_api_error(status, &body));
    }

    let parsed: ProfilesResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Invalid profiles response JSON: {e}"))?;
    let _ = state.db.replace_sync_profiles(&parsed.profiles);
    Ok(parsed.profiles)
}

#[tauri::command]
pub async fn sync_upsert_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    profile: SyncProfile,
) -> Result<i64, String> {
    let (path, mut session) = require_session(&app, state.secrets.as_ref())?;
    let url = format!("{SYNC_API_BASE}/profiles");
    let client = http_client()?;

    let resp = client
        .post(&url)
        .bearer_auth(&session.token)
        .json(&profile)
        .send()
        .await
        .map_err(|e| format!("Network error saving profile: {e}"))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read upsert profile response: {e}"))?;

    if !status.is_success() {
        return Err(extract_api_error(status, &body));
    }

    let parsed: UpsertProfileResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Invalid upsert profile response JSON: {e}"))?;

    if profile.deleted_at.is_some() {
        if session.active_profile_id.as_deref() == Some(profile.id.as_str()) {
            session.active_profile_id = None;
            session.last_synced_at = 0;
            session.last_progress_synced_at = 0;
        }
    } else {
        if session.active_profile_id.as_deref() != Some(profile.id.as_str()) {
            session.last_synced_at = 0;
            session.last_progress_synced_at = 0;
        }
        session.active_profile_id = Some(profile.id);
    }
    persist_session_metadata(&path, &session)?;

    Ok(parsed.server_time)
}

#[tauri::command]
pub async fn sync_playlists(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_id: String,
    local_changes: Vec<SyncPlaylistItem>,
) -> Result<SyncResponse, String> {
    let (path, mut session) = require_session(&app, state.secrets.as_ref())?;
    if session.active_profile_id.as_deref() != Some(profile_id.as_str()) {
        session.active_profile_id = Some(profile_id.clone());
        session.last_synced_at = 0;
        session.last_progress_synced_at = 0;
    }

    let url = format!("{SYNC_API_BASE}/sync");
    let client = http_client()?;
    let resp = client
        .post(&url)
        .bearer_auth(&session.token)
        .json(&SyncRequest {
            profile_id: &profile_id,
            last_synced_at: session.last_synced_at,
            changes: &local_changes,
        })
        .send()
        .await
        .map_err(|e| format!("Network error syncing playlists: {e}"))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read sync response: {e}"))?;

    if !status.is_success() {
        let err = extract_api_error(status, &body);
        log_error("sync", format!("POST /sync failed (sent {} items): {err}", local_changes.len()));
        return Err(err);
    }

    let parsed: SyncResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Invalid sync response JSON: {e}"))?;

    if !parsed.changes.is_empty() {
        let _ = state.db.upsert_synced_playlists(&parsed.changes);
    }

    log_info(
        "sync",
        format!(
            "POST /sync ok: pushed {} item(s), pulled {} item(s), server_time={}",
            local_changes.len(),
            parsed.changes.len(),
            parsed.server_time
        ),
    );

    session.last_synced_at = parsed.server_time;
    persist_session_metadata(&path, &session)?;

    Ok(parsed)
}

#[tauri::command]
pub async fn sync_progress(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<ProgressSyncSummary, String> {
    let (path, mut session) = require_session(&app, state.secrets.as_ref())?;
    let switching = session.active_profile_id.as_deref() != Some(profile_id.as_str());
    if switching {
        session.active_profile_id = Some(profile_id.clone());
        session.last_synced_at = 0;
        session.last_progress_synced_at = 0;
    }

    let include_all = session.last_progress_synced_at == 0;
    let local_changes = state
        .db
        .list_pending_watch_progress(&profile_id, include_all)
        .map_err(|e| e.to_string())?;
    let pushed_count = local_changes.len();
    let acked: Vec<(String, i64)> = local_changes
        .iter()
        .map(|item| (item.id.clone(), item.updated_at))
        .collect();

    let url = format!("{SYNC_API_BASE}/progress");
    let client = http_client()?;
    let resp = client
        .post(&url)
        .bearer_auth(&session.token)
        .json(&ProgressSyncRequest {
            profile_id: &profile_id,
            last_synced_at: session.last_progress_synced_at,
            changes: &local_changes,
        })
        .send()
        .await
        .map_err(|e| format!("Network error syncing watch progress: {e}"))?;

    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND
        || status == reqwest::StatusCode::METHOD_NOT_ALLOWED
    {
        log_info(
            "sync",
            format!(
                "POST /progress not deployed yet (HTTP {}); skipping progress sync",
                status.as_u16()
            ),
        );
        return Ok(ProgressSyncSummary {
            supported: false,
            pushed: 0,
            pulled: 0,
            server_time: 0,
        });
    }

    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read progress sync response: {e}"))?;

    if !status.is_success() {
        let err = extract_api_error(status, &body);
        log_error(
            "sync",
            format!("POST /progress failed (sent {pushed_count} item(s)): {err}"),
        );
        return Err(err);
    }

    let parsed: ProgressSyncResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Invalid progress sync response JSON: {e}"))?;

    if !acked.is_empty() {
        let _ = state.db.mark_watch_progress_synced(&acked);
    }

    let applied = if !parsed.changes.is_empty() {
        state
            .db
            .merge_remote_watch_progress(&parsed.changes)
            .map_err(|e| e.to_string())?
    } else {
        0
    };

    session.last_progress_synced_at = parsed.server_time;
    persist_session_metadata(&path, &session)?;

    log_info(
        "sync",
        format!(
            "POST /progress ok: pushed {pushed_count} item(s), pulled {} item(s) ({applied} applied), server_time={}",
            parsed.changes.len(),
            parsed.server_time
        ),
    );

    if applied > 0 {
        let _ = app.emit("winstream:history-updated", ());
    }

    Ok(ProgressSyncSummary {
        supported: true,
        pushed: pushed_count,
        pulled: parsed.changes.len(),
        server_time: parsed.server_time,
    })
}

#[tauri::command]
pub fn db_list_synced_playlists(state: State<'_, AppState>) -> Result<Vec<SyncPlaylistItem>, String> {
    state
        .db
        .list_synced_playlists()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn db_upsert_synced_playlists(
    state: State<'_, AppState>,
    items: Vec<SyncPlaylistItem>,
) -> Result<(), String> {
    state
        .db
        .upsert_synced_playlists(&items)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn db_list_sync_profiles(state: State<'_, AppState>) -> Result<Vec<SyncProfile>, String> {
    state.db.list_sync_profiles().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn db_replace_sync_profiles(
    state: State<'_, AppState>,
    profiles: Vec<SyncProfile>,
) -> Result<(), String> {
    state
        .db
        .replace_sync_profiles(&profiles)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_session_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "winstream_sync_test_{name}_{}",
            uuid::Uuid::new_v4()
        ));
        dir.join(SESSION_FILENAME)
    }

    #[test]
    fn session_round_trip_and_delete() {
        let path = temp_session_path("round_trip");
        assert_eq!(read_session_from_path(&path).expect("missing file ok"), None);

        let session = SyncSession {
            user_id: 42,
            email: "user@example.com".to_string(),
            token: "a".repeat(64),
            active_profile_id: Some("11111111-1111-4111-8111-111111111111".to_string()),
            last_synced_at: 1_734_860_000_000,
            last_progress_synced_at: 1_734_860_000_123,
        };

        persist_session_metadata(&path, &session).expect("write session");
        let loaded = read_session_from_path(&path).expect("read session");
        assert_eq!(
            loaded,
            Some(SyncSession {
                token: String::new(),
                ..session
            })
        );

        delete_session_at_path(&path).expect("delete session");
        assert_eq!(read_session_from_path(&path).expect("after delete"), None);
        delete_session_at_path(&path).expect("delete idempotent");

        if let Some(parent) = path.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }

    #[test]
    fn playlist_item_json_handles_nullable_deleted_at() {
        let active = SyncPlaylistItem {
            id: "22222222-2222-4222-8222-222222222222".to_string(),
            profile_id: "11111111-1111-4111-8111-111111111111".to_string(),
            playlist_name: "Favorites".to_string(),
            provider_id: "jstream-api".to_string(),
            media_id: "12345".to_string(),
            title: "Interstellar".to_string(),
            poster_url: Some("https://example.com/poster.jpg".to_string()),
            media_type: "movie".to_string(),
            updated_at: 1_734_860_000_000,
            deleted_at: None,
        };

        let json = serde_json::to_string(&active).expect("serialize active");
        assert!(json.contains("\"deleted_at\":null"));
        let decoded: SyncPlaylistItem = serde_json::from_str(&json).expect("deserialize active");
        assert_eq!(decoded, active);

        let deleted = SyncPlaylistItem {
            deleted_at: Some(1_734_860_005_000),
            poster_url: None,
            ..active
        };
        let del_json = serde_json::to_string(&deleted).expect("serialize deleted");
        assert!(del_json.contains("\"deleted_at\":1734860005000"));
        assert!(del_json.contains("\"poster_url\":null"));
        let del_decoded: SyncPlaylistItem =
            serde_json::from_str(&del_json).expect("deserialize deleted");
        assert_eq!(del_decoded, deleted);
    }

    #[test]
    fn extract_api_error_tags_unauthorized_and_prefers_json_fields() {
        let msg = extract_api_error(
            reqwest::StatusCode::UNAUTHORIZED,
            r#"{"error":"Invalid email or password"}"#,
        );
        assert_eq!(msg, "SESSION_EXPIRED: Invalid email or password");

        let fallback = extract_api_error(reqwest::StatusCode::BAD_GATEWAY, "upstream down");
        assert_eq!(fallback, "Sync server returned HTTP 502: upstream down");
    }

    #[test]
    fn sqlite_synced_playlists_and_profiles_round_trip() {
        let db = crate::storage::Database::open_in_memory().expect("in-memory db");
        let older = SyncPlaylistItem {
            id: "aaa".to_string(),
            profile_id: "p1".to_string(),
            playlist_name: "Favorites".to_string(),
            provider_id: "jstream-api".to_string(),
            media_id: "m1".to_string(),
            title: "Old Title".to_string(),
            poster_url: None,
            media_type: "movies".to_string(),
            updated_at: 100,
            deleted_at: None,
        };
        let newer = SyncPlaylistItem {
            title: "New Title".to_string(),
            updated_at: 200,
            ..older.clone()
        };
        let stale = SyncPlaylistItem {
            title: "Stale Title".to_string(),
            updated_at: 50,
            ..older.clone()
        };

        db.upsert_synced_playlists(&[older, newer, stale])
            .expect("upsert");
        let listed = db.list_synced_playlists().expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "New Title");

        let p = SyncProfile {
            id: "p1".to_string(),
            name: "Jerry".to_string(),
            avatar_color: "#6366f1".to_string(),
            updated_at: 123,
            deleted_at: None,
        };
        db.replace_sync_profiles(std::slice::from_ref(&p))
            .expect("replace profiles");
        assert_eq!(db.list_sync_profiles().expect("list profiles"), vec![p]);
    }

    #[test]
    fn sqlite_watch_progress_sync_lww_and_soft_delete() {
        let db = crate::storage::Database::open_in_memory().expect("in-memory db");
        let entry = db
            .record_history_launch(
                "provider:jstream-api",
                "4622284752710778936",
                Some("s1e2"),
                "Dexter",
                Some("Episode 2"),
                "https://cdn.example.com/signed.mp4",
                crate::models::StreamType::Mp4,
                &crate::models::QualityBadge::Fhd1080p,
                crate::models::MediaCategory::Series,
                Some("https://img.example.com/p.jpg"),
                120.0,
            )
            .expect("record launch");
        assert_eq!(entry.season_number, Some(1));
        assert_eq!(entry.episode_number, Some(2));

        let pending = db
            .list_pending_watch_progress("p1", false)
            .expect("pending");
        assert_eq!(pending.len(), 1);
        let ack = vec![(pending[0].id.clone(), pending[0].updated_at)];
        db.mark_watch_progress_synced(&ack).expect("ack");
        assert!(db
            .list_pending_watch_progress("p1", false)
            .expect("pending after ack")
            .is_empty());

        let stale_remote = SyncProgressItem {
            position_secs: 5.0,
            updated_at: pending[0].updated_at - 1000,
            ..pending[0].clone()
        };
        let newer_remote = SyncProgressItem {
            position_secs: 640.5,
            duration_secs: 3000.0,
            updated_at: pending[0].updated_at + 5000,
            ..pending[0].clone()
        };
        assert_eq!(
            db.merge_remote_watch_progress(&[stale_remote, newer_remote.clone()])
                .expect("merge"),
            1
        );
        let history = db.list_history(10).expect("list history");
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].position_secs, 640.5);
        assert_eq!(history[0].duration_secs, 3000.0);
        // Preserves local stream_url when merging remote progress
        assert_eq!(history[0].stream_url, "https://cdn.example.com/signed.mp4");

        let deleted_remote = SyncProgressItem {
            updated_at: newer_remote.updated_at + 5000,
            deleted_at: Some(newer_remote.updated_at + 5000),
            ..newer_remote
        };
        db.merge_remote_watch_progress(&[deleted_remote])
            .expect("merge tombstone");
        assert!(db.list_history(10).expect("list after tombstone").is_empty());
    }
}
