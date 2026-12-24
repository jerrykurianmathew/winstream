use crate::diagnostics::{log_error, log_info, log_warn};
use crate::error::AppError;
use crate::models::{
    ExternalIds, MediaCategory, SimklAccountStatus, SimklAuthPollResult, SimklListItem,
    SimklPinChallenge, SimklStatus, SimklSyncStatusEvent, SimklSyncSummary,
};
use crate::secrets::{SecretStore, SIMKL_TOKEN_KEY};
use crate::storage::Database;
use crate::tracker::{ScrobbleAction, ScrobbleEvent, TrackerProvider};
use async_trait::async_trait;
use chrono::Utc;
use reqwest::Client;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const SIMKL_API_BASE: &str = "https://api.simkl.com";
const SIMKL_OAUTH_SCOPE: &str = "media:read media:write";
const APP_NAME: &str = "WinStream";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct SimklProvider {
    db: Database,
    secrets: Arc<dyn SecretStore>,
    http: Client,
    app: Option<AppHandle>,
}

impl SimklProvider {
    pub fn new(db: Database, secrets: Arc<dyn SecretStore>, app: Option<AppHandle>) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(format!("{APP_NAME}/{APP_VERSION}"))
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            db,
            secrets,
            http,
            app,
        }
    }

    fn resolve_client_id(&self) -> Result<String, AppError> {
        let settings = self.db.get_settings()?;
        if !settings.simkl_client_id.trim().is_empty() {
            return Ok(settings.simkl_client_id.trim().to_string());
        }
        if let Some(compile_id) = option_env!("SIMKL_CLIENT_ID") {
            let trimmed = compile_id.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
        Err(AppError::TrackerAuthFailed {
            provider: "simkl".to_string(),
            message: "Simkl Client ID is not configured. Add your Simkl Client ID in Settings -> Simkl Integration.".to_string(),
        })
    }

    fn emit_status(&self, state: &str, message: Option<String>) {
        if let Some(app) = &self.app {
            let last_synced_at = self
                .db
                .get_setting_raw("simkl_last_synced")
                .ok()
                .flatten();
            let queued_count = self.db.count_sync_queue("simkl").unwrap_or(0);
            let _ = app.emit(
                "simkl://sync-status",
                SimklSyncStatusEvent {
                    state: state.to_string(),
                    last_synced_at,
                    queued_count,
                    message,
                },
            );
        }
    }

    fn query_params<'a>(&self, client_id: &'a str) -> [(&'static str, &'a str); 3] {
        [
            ("client_id", client_id),
            ("app-name", APP_NAME),
            ("app-version", APP_VERSION),
        ]
    }

    pub async fn start_pin_auth(&self) -> Result<SimklPinChallenge, AppError> {
        let client_id = self.resolve_client_id()?;
        let url = format!("{SIMKL_API_BASE}/oauth2/device");
        let resp = self
            .http
            .post(&url)
            .query(&self.query_params(&client_id))
            .header("simkl-api-key", &client_id)
            .form(&[
                ("client_id", client_id.as_str()),
                ("scope", SIMKL_OAUTH_SCOPE),
            ])
            .send()
            .await
            .map_err(|e| AppError::TrackerNetworkError {
                provider: "simkl".to_string(),
                message: e.to_string(),
                queued: false,
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::TrackerAuthFailed {
                provider: "simkl".to_string(),
                message: format!("Device code request failed ({status}): {body}"),
            });
        }

        let payload: Value = resp.json().await.map_err(|e| AppError::TrackerAuthFailed {
            provider: "simkl".to_string(),
            message: format!("Invalid Simkl device auth response: {e}"),
        })?;

        let device_code = payload
            .get("device_code")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::TrackerAuthFailed {
                provider: "simkl".to_string(),
                message: "Simkl response missing device_code".to_string(),
            })?
            .to_string();

        let user_code = payload
            .get("user_code")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::TrackerAuthFailed {
                provider: "simkl".to_string(),
                message: "Simkl response missing user_code".to_string(),
            })?
            .to_string();

        let verification_url = payload
            .get("verification_uri")
            .or_else(|| payload.get("verification_url"))
            .and_then(Value::as_str)
            .unwrap_or("https://simkl.com/pin")
            .to_string();

        let expires_in = payload.get("expires_in").and_then(Value::as_u64).unwrap_or(900);
        let interval = payload.get("interval").and_then(Value::as_u64).unwrap_or(5);

        let granted_device_scope = payload
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("(not returned)");
        log_info(
            "simkl",
            format!(
                "POST /oauth2/device ok (requested='{SIMKL_OAUTH_SCOPE}', returned='{granted_device_scope}', uri='{verification_url}')"
            ),
        );

        Ok(SimklPinChallenge {
            device_code,
            user_code,
            verification_url,
            expires_in,
            interval,
        })
    }

    pub async fn poll_pin_auth(&self, device_code: &str) -> Result<SimklAuthPollResult, AppError> {
        let client_id = self.resolve_client_id()?;
        let url = format!("{SIMKL_API_BASE}/oauth2/token");
        let resp = self
            .http
            .post(&url)
            .query(&self.query_params(&client_id))
            .header("simkl-api-key", &client_id)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", client_id.as_str()),
                ("device_code", device_code),
            ])
            .send()
            .await
            .map_err(|e| AppError::TrackerNetworkError {
                provider: "simkl".to_string(),
                message: e.to_string(),
                queued: false,
            })?;

        let status_code = resp.status();
        let body_text = resp.text().await.unwrap_or_default();
        let parsed: Value = serde_json::from_str(&body_text).unwrap_or(Value::Null);

        if status_code.is_success() {
            if let Some(access_token) = parsed.get("access_token").and_then(Value::as_str) {
                let granted_scope = parsed
                    .get("scope")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                log_info(
                    "simkl",
                    format!(
                        "POST /oauth2/token ok (granted_scope='{}')",
                        if granted_scope.is_empty() {
                            "(empty)"
                        } else {
                            granted_scope
                        }
                    ),
                );
                if !granted_scope.is_empty() && !granted_scope.contains("media:write") {
                    log_warn(
                        "simkl",
                        format!("Simkl token missing 'media:write' (got '{granted_scope}')"),
                    );
                }
                self.secrets.set_secret(SIMKL_TOKEN_KEY, access_token)?;
                let username = self
                    .fetch_username(access_token, &client_id)
                    .await
                    .unwrap_or_else(|| "Simkl Member".to_string());
                self.db.set_setting_raw("simkl_username", &username)?;
                let _ = self.sync_lists().await;
                let scope_note = if !granted_scope.is_empty() && !granted_scope.contains("media:write") {
                    Some(format!(
                        "Connected read-only (scope: {granted_scope}). Check your Simkl app settings for media:write and revoke old consent on simkl.com."
                    ))
                } else {
                    None
                };
                return Ok(SimklAuthPollResult {
                    status: "authorized".to_string(),
                    username: Some(username),
                    message: scope_note,
                });
            }
        }

        let err_code = parsed
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();

        if status_code.as_u16() == 400
            && (err_code == "authorization_pending" || err_code == "slow_down" || err_code.is_empty())
        {
            return Ok(SimklAuthPollResult {
                status: "pending".to_string(),
                username: None,
                message: None,
            });
        }

        Ok(SimklAuthPollResult {
            status: "error".to_string(),
            username: None,
            message: Some(
                parsed
                    .get("error_description")
                    .and_then(Value::as_str)
                    .unwrap_or("Authorization expired or declined")
                    .to_string(),
            ),
        })
    }

    async fn fetch_username(&self, token: &str, client_id: &str) -> Option<String> {
        let resp = self
            .http
            .post(format!("{SIMKL_API_BASE}/users/settings"))
            .query(&self.query_params(client_id))
            .header("Authorization", format!("Bearer {token}"))
            .header("simkl-api-key", client_id)
            .header("Content-Type", "application/json")
            .json(&json!({}))
            .send()
            .await
            .ok()?;

        if !resp.status().is_success() {
            log_warn(
                "simkl",
                format!("POST /users/settings returned HTTP {}", resp.status().as_u16()),
            );
            return None;
        }
        let val: Value = resp.json().await.ok()?;
        val.get("user")
            .and_then(|u| u.get("name"))
            .and_then(Value::as_str)
            .map(ToString::to_string)
    }

    async fn flush_queue(&self, token: &str, client_id: &str) -> usize {
        let queued = match self.db.list_sync_queue("simkl") {
            Ok(q) => q,
            Err(_) => return 0,
        };
        let mut flushed = 0usize;

        for action in queued {
            if action.attempts >= 10 {
                let _ = self.db.delete_sync_queue_item(action.id);
                continue;
            }
            let Ok(payload) = serde_json::from_str::<Value>(&action.payload_json) else {
                let _ = self.db.delete_sync_queue_item(action.id);
                continue;
            };

            let endpoint = match action.action_type.as_str() {
                "scrobble_stop" => format!("{SIMKL_API_BASE}/scrobble/stop"),
                "sync_history" => format!("{SIMKL_API_BASE}/sync/history"),
                "add_to_list" => format!("{SIMKL_API_BASE}/sync/add-to-list"),
                _ => {
                    let _ = self.db.delete_sync_queue_item(action.id);
                    continue;
                }
            };

            let res = self
                .http
                .post(&endpoint)
                .query(&self.query_params(client_id))
                .header("Authorization", format!("Bearer {token}"))
                .header("simkl-api-key", client_id)
                .header("Content-Type", "application/json")
                .json(&payload)
                .send()
                .await;

            match res {
                Ok(r) => match classify_simkl_http_status(r.status().as_u16()) {
                    SimklHttpOutcome::Success => {
                        let _ = self.db.delete_sync_queue_item(action.id);
                        flushed += 1;
                    }
                    SimklHttpOutcome::PermanentReject => {
                        // Drop permanently invalid/duplicate/unmatched entries (400/404/409/422)
                        // so they do not head-of-line block valid queued updates.
                        let _ = self.db.delete_sync_queue_item(action.id);
                        continue;
                    }
                    SimklHttpOutcome::Unauthorized => {
                        break;
                    }
                    SimklHttpOutcome::TransientRetry => {
                        let _ = self.db.bump_sync_queue_attempt(action.id);
                        break;
                    }
                },
                Err(_) => {
                    let _ = self.db.bump_sync_queue_attempt(action.id);
                    break;
                }
            }
        }
        flushed
    }

    async fn send_or_queue(
        &self,
        endpoint_path: &str,
        queue_action_type: Option<&str>,
        payload: &Value,
    ) -> Result<bool, AppError> {
        let Some(token) = self.secrets.get_secret(SIMKL_TOKEN_KEY)? else {
            return Ok(false);
        };
        let client_id = self.resolve_client_id()?;
        let url = format!("{SIMKL_API_BASE}{endpoint_path}");

        let res = self
            .http
            .post(&url)
            .query(&self.query_params(&client_id))
            .header("Authorization", format!("Bearer {token}"))
            .header("simkl-api-key", &client_id)
            .header("Content-Type", "application/json")
            .json(payload)
            .send()
            .await;

        match res {
            Ok(resp) => {
                let status_u16 = resp.status().as_u16();
                match classify_simkl_http_status(status_u16) {
                    SimklHttpOutcome::Success => {
                        log_info("simkl", format!("POST {endpoint_path} -> HTTP {status_u16}"));
                        Ok(true)
                    }
                    SimklHttpOutcome::Unauthorized => {
                        log_error("simkl", format!("POST {endpoint_path} -> HTTP 401 unauthorized"));
                        Err(AppError::TrackerAuthFailed {
                            provider: "simkl".to_string(),
                            message: "Simkl session expired. Please reconnect your Simkl account."
                                .to_string(),
                        })
                    }
                    SimklHttpOutcome::PermanentReject => {
                        let body = resp.text().await.unwrap_or_default();
                        if endpoint_path == "/scrobble/stop" && status_u16 == 409 {
                            log_info(
                                "simkl",
                                "POST /scrobble/stop -> HTTP 409 (duplicate scrobble within 1h; already recorded)",
                            );
                        } else {
                            log_warn(
                                "simkl",
                                format!(
                                    "POST {endpoint_path} rejected (HTTP {status_u16}): {}",
                                    body.chars().take(200).collect::<String>()
                                ),
                            );
                        }
                        if status_u16 == 403 && body.contains("insufficient_scope") {
                            self.emit_status(
                                "error",
                                Some(
                                    "Simkl token lacks write permission (media:write). Disconnect & reconnect Simkl in Settings."
                                        .to_string(),
                                ),
                            );
                        }
                        Ok(false)
                    }
                    SimklHttpOutcome::TransientRetry => {
                        let msg = format!("HTTP {status_u16}");
                        log_warn("simkl", format!("POST {endpoint_path} transient failure ({msg})"));
                        if let Some(action_type) = queue_action_type {
                            let payload_str = serde_json::to_string(payload)?;
                            self.db
                                .enqueue_sync_action("simkl", action_type, &payload_str)?;
                            self.emit_status("offline", Some(format!("Queued for sync ({msg})")));
                            return Ok(false);
                        }
                        Err(AppError::TrackerNetworkError {
                            provider: "simkl".to_string(),
                            message: msg,
                            queued: false,
                        })
                    }
                }
            }
            Err(err) => {
                log_warn("simkl", format!("POST {endpoint_path} network error: {err}"));
                if let Some(action_type) = queue_action_type {
                    let payload_str = serde_json::to_string(payload)?;
                    self.db.enqueue_sync_action("simkl", action_type, &payload_str)?;
                    self.emit_status("offline", Some("Offline — mutation queued".to_string()));
                    return Ok(false);
                }
                Err(AppError::TrackerNetworkError {
                    provider: "simkl".to_string(),
                    message: err.to_string(),
                    queued: false,
                })
            }
        }
    }
}

#[async_trait]
impl TrackerProvider for SimklProvider {
    fn provider_id(&self) -> &'static str {
        "simkl"
    }

    async fn account_status(&self) -> Result<SimklAccountStatus, AppError> {
        let token_present = self.secrets.get_secret(SIMKL_TOKEN_KEY)?.is_some();
        let username = self.db.get_setting_raw("simkl_username")?;
        let last_synced_at = self.db.get_setting_raw("simkl_last_synced")?;
        let queued_count = self.db.count_sync_queue("simkl")?;
        let has_client_id = self.resolve_client_id().is_ok();

        Ok(SimklAccountStatus {
            connected: token_present,
            username,
            last_synced_at,
            queued_count,
            has_client_id,
        })
    }

    async fn sync_lists(&self) -> Result<SimklSyncSummary, AppError> {
        let Some(token) = self.secrets.get_secret(SIMKL_TOKEN_KEY)? else {
            return Err(AppError::TrackerAuthFailed {
                provider: self.provider_id().to_string(),
                message: "Not signed in to Simkl".to_string(),
            });
        };
        let client_id = self.resolve_client_id()?;
        self.emit_status("syncing", None);

        let flushed = self.flush_queue(&token, &client_id).await;

        let prev_activities = self.db.get_setting_raw("simkl_last_activities")?;
        let act_resp = self
            .http
            .get(format!("{SIMKL_API_BASE}/sync/activities"))
            .query(&self.query_params(&client_id))
            .header("Authorization", format!("Bearer {token}"))
            .header("simkl-api-key", &client_id)
            .send()
            .await
            .map_err(|e| {
                self.emit_status("offline", Some(e.to_string()));
                AppError::TrackerNetworkError {
                    provider: "simkl".to_string(),
                    message: e.to_string(),
                    queued: false,
                }
            })?;

        if act_resp.status().as_u16() == 401 {
            self.emit_status("error", Some("Simkl token expired".to_string()));
            return Err(AppError::TrackerAuthFailed {
                provider: "simkl".to_string(),
                message: "Simkl session expired. Please reconnect.".to_string(),
            });
        }

        let activities_text = act_resp.text().await.unwrap_or_default();
        let last_synced = self.db.get_setting_raw("simkl_last_synced")?;
        if flushed == 0
            && prev_activities.as_deref() == Some(activities_text.as_str())
            && last_synced.is_some()
        {
            let now = Utc::now().to_rfc3339();
            let remaining = self.db.count_sync_queue("simkl")?;
            let count = self.db.get_library_snapshot()?.simkl_items.len();
            self.emit_status("idle", None);
            return Ok(SimklSyncSummary {
                item_count: count,
                flushed_queue_count: flushed,
                synced_at: now,
                remaining_queued: remaining,
            });
        }

        let date_from_param = last_synced.as_deref();
        let mut collected: Vec<SimklListItem> = Vec::new();
        let statuses = [
            SimklStatus::Watching,
            SimklStatus::PlanToWatch,
            SimklStatus::Completed,
            SimklStatus::Hold,
            SimklStatus::Dropped,
        ];
        let media_types = ["movies", "shows", "anime"];

        for media_type in media_types {
            for status in statuses {
                let url = format!(
                    "{SIMKL_API_BASE}/sync/all-items/{media_type}/{}",
                    status.as_str()
                );
                let mut req = self
                    .http
                    .get(&url)
                    .query(&self.query_params(&client_id))
                    .query(&[("extended", "full")]);
                if let Some(df) = date_from_param {
                    req = req.query(&[("date_from", df)]);
                }
                let resp = req
                    .header("Authorization", format!("Bearer {token}"))
                    .header("simkl-api-key", &client_id)
                    .send()
                    .await
                    .map_err(|e| {
                        self.emit_status("offline", Some(e.to_string()));
                        AppError::TrackerNetworkError {
                            provider: "simkl".to_string(),
                            message: e.to_string(),
                            queued: false,
                        }
                    })?;

                if !resp.status().is_success() {
                    continue;
                }
                if let Ok(json_body) = resp.json::<Value>().await {
                    parse_simkl_all_items(&json_body, media_type, status, &mut collected);
                }
            }
        }

        let full_replace = date_from_param.is_none();
        self.db.replace_simkl_items(&collected, full_replace)?;
        let now = Utc::now().to_rfc3339();
        self.db.set_setting_raw("simkl_last_activities", &activities_text)?;
        self.db.set_setting_raw("simkl_last_synced", &now)?;

        let remaining = self.db.count_sync_queue("simkl")?;
        let total_items = self.db.get_library_snapshot()?.simkl_items.len();
        self.emit_status("idle", None);

        Ok(SimklSyncSummary {
            item_count: total_items,
            flushed_queue_count: flushed,
            synced_at: now,
            remaining_queued: remaining,
        })
    }

    async fn scrobble(&self, event: ScrobbleEvent) -> Result<(), AppError> {
        let Some(ids) = event.external_ids.as_ref().filter(|e| has_any_id(e)) else {
            return Ok(());
        };
        if self.secrets.get_secret(SIMKL_TOKEN_KEY)?.is_none() {
            return Ok(());
        }

        let ids_json = build_simkl_ids_json(ids);
        let progress = event.progress_pct.clamp(0.0, 100.0);
        if event.action == ScrobbleAction::Stop && !event.completed && progress < 1.0 {
            return Ok(());
        }
        let payload = match event.category {
            MediaCategory::Series | MediaCategory::Anime => json!({
                "show": {
                    "title": event.title,
                    "ids": ids_json,
                },
                "episode": {
                    "season": event.season_number.unwrap_or(1),
                    "number": event.episode_number.unwrap_or(1),
                },
                "progress": progress,
            }),
            MediaCategory::Movies | MediaCategory::Live => json!({
                "movie": {
                    "title": event.title,
                    "ids": ids_json,
                },
                "progress": progress,
            }),
        };

        let (endpoint, queue_type) = match event.action {
            ScrobbleAction::Start => ("/scrobble/start", None),
            ScrobbleAction::Pause => ("/scrobble/pause", None),
            ScrobbleAction::Stop => ("/scrobble/stop", Some("scrobble_stop")),
        };

        let _sent = self.send_or_queue(endpoint, queue_type, &payload).await?;
        if event.action == ScrobbleAction::Stop && event.completed {
            let history_payload = match event.category {
                MediaCategory::Series | MediaCategory::Anime => json!({
                    "shows": [{
                        "title": event.title,
                        "ids": build_simkl_ids_json(ids),
                        "seasons": [{
                            "number": event.season_number.unwrap_or(1),
                            "episodes": [{ "number": event.episode_number.unwrap_or(1) }]
                        }]
                    }]
                }),
                MediaCategory::Movies | MediaCategory::Live => json!({
                    "movies": [{
                        "title": event.title,
                        "ids": build_simkl_ids_json(ids),
                    }]
                }),
            };
            let _ = self
                .send_or_queue("/sync/history", Some("sync_history"), &history_payload)
                .await;
        }
        Ok(())
    }

    async fn update_status(
        &self,
        ids: &ExternalIds,
        title: &str,
        year: Option<i32>,
        category: MediaCategory,
        status: SimklStatus,
    ) -> Result<(), AppError> {
        if !has_any_id(ids) {
            return Err(AppError::RepoValidationFailed {
                message: "Cannot sync item without Simkl, IMDb, TMDB, or MAL ID".to_string(),
            });
        }

        let ids_json = build_simkl_ids_json(ids);
        let entry = json!({
            "to": status.as_str(),
            "title": title,
            "year": year,
            "ids": ids_json,
        });
        let payload = match category {
            MediaCategory::Series => json!({ "shows": [entry] }),
            MediaCategory::Anime => json!({ "anime": [entry] }),
            MediaCategory::Movies | MediaCategory::Live => json!({ "movies": [entry] }),
        };

        let sent = self
            .send_or_queue("/sync/add-to-list", Some("add_to_list"), &payload)
            .await?;

        if let Some(simkl_id) = ids.simkl_id {
            let mt = match category {
                MediaCategory::Series => "shows",
                MediaCategory::Anime => "anime",
                MediaCategory::Movies | MediaCategory::Live => "movies",
            };
            self.db
                .upsert_simkl_single(simkl_id, mt, status, title, year, ids)?;
        }

        if !sent {
            return Err(AppError::TrackerNetworkError {
                provider: "simkl".to_string(),
                message: "Queued offline for Simkl sync".to_string(),
                queued: true,
            });
        }
        Ok(())
    }

    async fn disconnect(&self) -> Result<(), AppError> {
        if let Some(token) = self.secrets.get_secret(SIMKL_TOKEN_KEY)? {
            if let Ok(client_id) = self.resolve_client_id() {
                let _ = self
                    .http
                    .post(format!("{SIMKL_API_BASE}/oauth2/revoke"))
                    .query(&self.query_params(&client_id))
                    .header("Content-Type", "application/json")
                    .json(&json!({ "token": token, "client_id": client_id }))
                    .send()
                    .await;
            }
            self.secrets.delete_secret(SIMKL_TOKEN_KEY)?;
        }
        self.db.clear_simkl_cache()?;
        self.emit_status("idle", None);
        Ok(())
    }
}

pub(crate) fn has_any_id(ids: &ExternalIds) -> bool {
    ids.simkl_id.is_some()
        || ids.imdb_id.is_some()
        || ids.tmdb_id.is_some()
        || ids.mal_id.is_some()
}

fn build_simkl_ids_json(ids: &ExternalIds) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(v) = ids.simkl_id {
        map.insert("simkl".to_string(), json!(v));
    }
    if let Some(v) = &ids.imdb_id {
        map.insert("imdb".to_string(), json!(v));
    }
    if let Some(v) = ids.tmdb_id {
        map.insert("tmdb".to_string(), json!(v));
    }
    if let Some(v) = ids.mal_id {
        map.insert("mal".to_string(), json!(v));
    }
    Value::Object(map)
}

fn parse_simkl_all_items(
    body: &Value,
    media_type: &str,
    default_status: SimklStatus,
    out: &mut Vec<SimklListItem>,
) {
    let array_key = match media_type {
        "movies" => "movies",
        "shows" => "shows",
        _ => "anime",
    };
    let Some(entries) = body.get(array_key).and_then(Value::as_array) else {
        return;
    };

    let inner_key = if media_type == "movies" { "movie" } else { "show" };
    for entry in entries {
        let Some(obj) = entry.get(inner_key) else {
            continue;
        };
        let ids = obj.get("ids");
        let Some(simkl_id) = ids.and_then(|i| i.get("simkl")).and_then(Value::as_u64) else {
            continue;
        };
        let title = obj
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Untitled")
            .to_string();
        let year = obj.get("year").and_then(Value::as_i64).map(|y| y as i32);
        let poster_url = obj
            .get("poster")
            .and_then(Value::as_str)
            .map(|p| format!("https://simkl.in/posters/{p}_m.jpg"));
        let imdb_id = ids
            .and_then(|i| i.get("imdb"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let tmdb_id = ids
            .and_then(|i| i.get("tmdb"))
            .and_then(Value::as_u64)
            .or_else(|| {
                ids.and_then(|i| i.get("tmdb"))
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<u64>().ok())
            });
        let mal_id = ids
            .and_then(|i| i.get("mal"))
            .and_then(Value::as_u64)
            .or_else(|| {
                ids.and_then(|i| i.get("mal"))
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<u64>().ok())
            });
        let status = entry
            .get("status")
            .and_then(Value::as_str)
            .and_then(SimklStatus::from_str)
            .unwrap_or(default_status);
        let watched_episodes = entry
            .get("watched_episodes_count")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let total_episodes = entry
            .get("total_episodes_count")
            .and_then(Value::as_u64)
            .map(|v| v as u32);
        let updated_at = entry
            .get("last_watched_at")
            .and_then(Value::as_str)
            .map(ToString::to_string);

        out.push(SimklListItem {
            simkl_id,
            media_type: media_type.to_string(),
            status,
            title,
            year,
            poster_url,
            imdb_id,
            tmdb_id,
            mal_id,
            watched_episodes,
            total_episodes,
            updated_at,
            matched_item: None,
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SimklHttpOutcome {
    Success,
    Unauthorized,
    PermanentReject,
    TransientRetry,
}

fn classify_simkl_http_status(status: u16) -> SimklHttpOutcome {
    match status {
        200..=299 => SimklHttpOutcome::Success,
        401 => SimklHttpOutcome::Unauthorized,
        408 | 429 | 500..=599 => SimklHttpOutcome::TransientRetry,
        400..=499 => SimklHttpOutcome::PermanentReject,
        _ => SimklHttpOutcome::TransientRetry,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_simkl_http_status_for_queue_handling() {
        assert_eq!(classify_simkl_http_status(200), SimklHttpOutcome::Success);
        assert_eq!(classify_simkl_http_status(204), SimklHttpOutcome::Success);
        assert_eq!(classify_simkl_http_status(401), SimklHttpOutcome::Unauthorized);
        assert_eq!(classify_simkl_http_status(400), SimklHttpOutcome::PermanentReject);
        assert_eq!(classify_simkl_http_status(404), SimklHttpOutcome::PermanentReject);
        assert_eq!(classify_simkl_http_status(409), SimklHttpOutcome::PermanentReject);
        assert_eq!(classify_simkl_http_status(422), SimklHttpOutcome::PermanentReject);
        assert_eq!(classify_simkl_http_status(408), SimklHttpOutcome::TransientRetry);
        assert_eq!(classify_simkl_http_status(429), SimklHttpOutcome::TransientRetry);
        assert_eq!(classify_simkl_http_status(500), SimklHttpOutcome::TransientRetry);
        assert_eq!(classify_simkl_http_status(503), SimklHttpOutcome::TransientRetry);
    }
}
