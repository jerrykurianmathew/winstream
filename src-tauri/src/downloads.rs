use crate::commands::AppState;
use crate::diagnostics::{log_error, log_info};
use crate::repo::{sanitize_headers, validate_http_url};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, RANGE};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;

pub const EVENT_DOWNLOAD_PROGRESS: &str = "winstream:download-progress";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub item_id: String,
    pub episode_key: Option<String>,
    pub title: String,
    pub episode_title: Option<String>,
    pub category: String,
    pub poster_url: Option<String>,
    pub source_url: String,
    pub file_path: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub status: String,
    pub error_msg: Option<String>,
    pub headers_json: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartDownloadPayload {
    pub plugin_id: String,
    pub plugin_name: String,
    pub item_id: String,
    pub episode_key: Option<String>,
    pub title: String,
    pub episode_title: Option<String>,
    pub category: String,
    pub poster_url: Option<String>,
    pub source_url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
}

#[derive(Default, Clone)]
pub struct DownloadManager {
    active_cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl DownloadManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn register(&self, id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.active_cancels.lock() {
            guard.insert(id.to_string(), flag.clone());
        }
        flag
    }

    fn signal_pause(&self, id: &str) {
        if let Ok(guard) = self.active_cancels.lock() {
            if let Some(flag) = guard.get(id) {
                flag.store(true, Ordering::SeqCst);
            }
        }
    }

    fn unregister(&self, id: &str) {
        if let Ok(mut guard) = self.active_cancels.lock() {
            guard.remove(id);
        }
    }
}

fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().replace("  ", " ");
    let limited: String = trimmed.chars().take(64).collect();
    if limited.is_empty() {
        "video".to_string()
    } else {
        limited
    }
}

fn infer_extension(url: &str) -> &'static str {
    let lower = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    if lower.ends_with(".mkv") {
        "mkv"
    } else if lower.ends_with(".webm") {
        "webm"
    } else if lower.ends_with(".m4v") {
        "m4v"
    } else {
        "mp4"
    }
}

fn is_hls_url(url: &str) -> bool {
    let lower = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    lower.ends_with(".m3u8") || lower.ends_with(".m3u")
}

fn downloads_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app_data_dir: {e}"))?
        .join("downloads");
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create downloads dir: {e}"))?;
    Ok(dir)
}

fn spawn_download_task(
    app: AppHandle,
    db: crate::storage::Database,
    manager: DownloadManager,
    item: DownloadItem,
    headers: HashMap<String, String>,
) {
    let cancel_flag = manager.register(&item.id);
    tauri::async_runtime::spawn(async move {
        let mut current = item;
        current.status = "downloading".to_string();
        current.error_msg = None;
        let _ = db.upsert_download(&current);
        let _ = app.emit(EVENT_DOWNLOAD_PROGRESS, &current);

        let result = run_download_loop(&app, &db, &mut current, &headers, &cancel_flag).await;
        manager.unregister(&current.id);

        match result {
            Ok(paused) => {
                if paused {
                    current.status = "paused".to_string();
                    current.error_msg = None;
                } else {
                    current.status = "completed".to_string();
                    current.error_msg = None;
                    if current.total_bytes == 0 {
                        current.total_bytes = current.downloaded_bytes;
                    }
                    log_info(
                        "downloads",
                        format!("Completed download '{}' ({} bytes)", current.title, current.downloaded_bytes),
                    );
                }
            }
            Err(err) => {
                current.status = "failed".to_string();
                current.error_msg = Some(err.clone());
                log_error("downloads", format!("Download '{}' failed: {err}", current.title));
            }
        }
        let _ = db.upsert_download(&current);
        let _ = app.emit(EVENT_DOWNLOAD_PROGRESS, &current);
    });
}

async fn run_download_loop(
    app: &AppHandle,
    db: &crate::storage::Database,
    item: &mut DownloadItem,
    headers: &HashMap<String, String>,
    cancel_flag: &Arc<AtomicBool>,
) -> Result<bool, String> {
    let valid_url = validate_http_url(&item.source_url, "sourceUrl")?;
    let path = Path::new(&item.file_path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create folder: {e}"))?;
    }

    let existing_len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    item.downloaded_bytes = existing_len;

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut header_map = HeaderMap::new();
    if let Ok(clean) = sanitize_headers(headers) {
        for (k, v) in clean {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(&v),
            ) {
                header_map.insert(name, val);
            }
        }
    }

    let mut req = client.get(&valid_url).headers(header_map);
    if existing_len > 0 {
        req = req.header(RANGE, format!("bytes={existing_len}-"));
    }

    let mut resp = req.send().await.map_err(|e| format!("Network error: {e}"))?;
    let status = resp.status().as_u16();
    if status == 416 && existing_len > 0 {
        item.total_bytes = existing_len;
        return Ok(false);
    }
    if !(200..300).contains(&status) {
        return Err(format!("Server returned HTTP {status}"));
    }

    let resuming = status == 206 && existing_len > 0;
    if !resuming {
        item.downloaded_bytes = 0;
        if let Some(len) = resp.content_length() {
            item.total_bytes = len;
        }
    } else if item.total_bytes == 0 {
        if let Some(len) = resp.content_length() {
            item.total_bytes = existing_len + len;
        }
    }

    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(resuming)
        .truncate(!resuming)
        .open(path)
        .map_err(|e| format!("Failed to open target file: {e}"))?;

    let mut last_emit = Instant::now();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Download interrupted: {e}"))?
    {
        if cancel_flag.load(Ordering::SeqCst) {
            let _ = file.flush();
            return Ok(true);
        }
        file.write_all(&chunk)
            .map_err(|e| format!("Disk write error: {e}"))?;
        item.downloaded_bytes = item.downloaded_bytes.saturating_add(chunk.len() as u64);

        if last_emit.elapsed() >= Duration::from_millis(350) {
            let _ = db.upsert_download(item);
            let _ = app.emit(EVENT_DOWNLOAD_PROGRESS, &*item);
            last_emit = Instant::now();
        }
    }

    file.flush()
        .map_err(|e| format!("Failed to flush file: {e}"))?;
    Ok(false)
}

#[tauri::command]
pub fn list_downloads(state: State<'_, AppState>) -> Result<Vec<DownloadItem>, String> {
    state.db.list_downloads().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn start_download(
    app: AppHandle,
    state: State<'_, AppState>,
    payload: StartDownloadPayload,
) -> Result<DownloadItem, String> {
    if is_hls_url(&payload.source_url) {
        return Err(
            "Direct MP4/MKV streams are supported for offline download. Select an MP4 quality source instead of HLS (.m3u8)."
                .to_string(),
        );
    }
    let valid_url = validate_http_url(&payload.source_url, "sourceUrl")?;
    let dir = downloads_dir(&app)?;
    let id = Uuid::new_v4().to_string();
    let base_name = if let Some(ref ep) = payload.episode_key {
        format!("{}_{}", payload.title, ep)
    } else {
        payload.title.clone()
    };
    let ext = infer_extension(&valid_url);
    let file_name = format!("{}_{}.{}", sanitize_filename(&base_name), &id[..8], ext);
    let file_path = dir.join(file_name);
    let headers_json = if payload.headers.is_empty() {
        None
    } else {
        serde_json::to_string(&payload.headers).ok()
    };

    let item = DownloadItem {
        id,
        plugin_id: payload.plugin_id,
        plugin_name: payload.plugin_name,
        item_id: payload.item_id,
        episode_key: payload.episode_key,
        title: payload.title,
        episode_title: payload.episode_title,
        category: payload.category,
        poster_url: payload.poster_url,
        source_url: valid_url,
        file_path: file_path.to_string_lossy().to_string(),
        total_bytes: 0,
        downloaded_bytes: 0,
        status: "queued".to_string(),
        error_msg: None,
        headers_json,
        created_at: chrono::Utc::now().timestamp_millis(),
    };

    state.db.upsert_download(&item).map_err(|e| e.to_string())?;
    spawn_download_task(
        app,
        state.db.clone(),
        state.downloads.clone(),
        item.clone(),
        payload.headers,
    );
    Ok(item)
}

#[tauri::command]
pub fn pause_download(
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    state.downloads.signal_pause(&download_id);
    if let Some(mut item) = state.db.get_download(&download_id).map_err(|e| e.to_string())? {
        if item.status == "downloading" || item.status == "queued" {
            item.status = "paused".to_string();
            let _ = state.db.upsert_download(&item);
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn resume_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<DownloadItem, String> {
    let item = state
        .db
        .get_download(&download_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Download not found".to_string())?;
    if item.status == "completed" {
        return Ok(item);
    }
    let headers: HashMap<String, String> = item
        .headers_json
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    spawn_download_task(
        app,
        state.db.clone(),
        state.downloads.clone(),
        item.clone(),
        headers,
    );
    Ok(item)
}

#[tauri::command]
pub fn delete_download(
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    state.downloads.signal_pause(&download_id);
    if let Some(item) = state.db.get_download(&download_id).map_err(|e| e.to_string())? {
        let p = Path::new(&item.file_path);
        if p.exists() {
            let _ = fs::remove_file(p);
        }
    }
    state
        .db
        .delete_download(&download_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_local_stream_url(
    state: State<'_, AppState>,
    download_id: String,
) -> Result<String, String> {
    let item = state
        .db
        .get_download(&download_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Download not found".to_string())?;
    let path = PathBuf::from(&item.file_path);
    if !path.is_file() {
        return Err("Downloaded file is missing from disk".to_string());
    }
    state
        .proxy
        .register_local_file(&path)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_filenames_and_detects_hls() {
        assert_eq!(sanitize_filename("One Piece: E01?"), "One Piece_ E01_");
        assert!(is_hls_url("https://cdn.test/master.m3u8?token=1"));
        assert!(!is_hls_url("https://cdn.test/video.mp4?sign=1"));
        assert_eq!(infer_extension("https://cdn.test/movie.mkv?a=1"), "mkv");
    }
}
