use crate::commands::AppState;
use crate::diagnostics::{log_error, log_info};
use crate::providers::native::{
    extract_url_origin, has_path_traversal, is_allowed_bdix_url, public_redirect_policy,
    SsrfSafeDnsResolver, UrlOrigin,
};
use crate::repo::{sanitize_headers, validate_public_http_url};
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
use tokio::sync::Semaphore;
use uuid::Uuid;

const MAX_CONCURRENT_DOWNLOADS: usize = 2;
const MAX_HTTP_RETRIES: usize = 3;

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

#[derive(Clone)]
pub struct DownloadManager {
    active_cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    semaphore: Arc<Semaphore>,
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self {
            active_cancels: Arc::new(Mutex::new(HashMap::new())),
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS)),
        }
    }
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
    locked_bdix_scope: Option<(UrlOrigin, Option<String>)>,
) {
    let cancel_flag = manager.register(&item.id);
    tauri::async_runtime::spawn(async move {
        let mut current = item;
        current.status = "queued".to_string();
        current.error_msg = None;
        let _ = db.upsert_download(&current);
        let _ = app.emit(EVENT_DOWNLOAD_PROGRESS, &current);

        let Ok(_permit) = manager.semaphore.clone().acquire_owned().await else {
            manager.unregister(&current.id);
            return;
        };

        if cancel_flag.load(Ordering::SeqCst) {
            manager.unregister(&current.id);
            current.status = "paused".to_string();
            let _ = db.upsert_download(&current);
            let _ = app.emit(EVENT_DOWNLOAD_PROGRESS, &current);
            return;
        }

        current.status = "downloading".to_string();
        current.error_msg = None;
        let _ = db.upsert_download(&current);
        let _ = app.emit(EVENT_DOWNLOAD_PROGRESS, &current);

        let result = if is_hls_url(&current.source_url) {
            run_hls_download_loop(
                &app,
                &db,
                &mut current,
                &headers,
                &cancel_flag,
                locked_bdix_scope.as_ref(),
            )
            .await
        } else {
            run_download_loop(
                &app,
                &db,
                &mut current,
                &headers,
                &cancel_flag,
                locked_bdix_scope.as_ref(),
            )
            .await
        };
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

fn validate_download_url(
    raw_url: &str,
    field_name: &str,
    locked_bdix_scope: Option<&(UrlOrigin, Option<String>)>,
) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if let Some((allowed_origin, share_prefix)) = locked_bdix_scope {
        if !is_allowed_bdix_url(trimmed, false) || has_path_traversal(trimmed) {
            return Err(format!("{field_name} violates BDIX safety checks"));
        }
        let parsed =
            reqwest::Url::parse(trimmed).map_err(|e| format!("{field_name} is invalid: {e}"))?;
        if extract_url_origin(&parsed).as_ref() != Some(allowed_origin) {
            return Err(format!("{field_name} escaped locked BDIX origin"));
        }
        if let Some(prefix) = share_prefix {
            if !parsed.path().starts_with(prefix.as_str()) {
                return Err(format!("{field_name} escaped locked BDIX share prefix"));
            }
        }
        Ok(trimmed.to_string())
    } else {
        validate_public_http_url(trimmed, field_name)
    }
}

async fn run_download_loop(
    app: &AppHandle,
    db: &crate::storage::Database,
    item: &mut DownloadItem,
    headers: &HashMap<String, String>,
    cancel_flag: &Arc<AtomicBool>,
    locked_bdix_scope: Option<&(UrlOrigin, Option<String>)>,
) -> Result<bool, String> {
    let valid_url = validate_download_url(&item.source_url, "sourceUrl", locked_bdix_scope)?;
    let path = Path::new(&item.file_path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create folder: {e}"))?;
    }

    let existing_len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    item.downloaded_bytes = existing_len;

    let client = build_download_client(locked_bdix_scope)?;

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

    let mut resp = {
        let mut attempt = 0usize;
        loop {
            let mut req = client.get(&valid_url).headers(header_map.clone());
            if existing_len > 0 {
                req = req.header(RANGE, format!("bytes={existing_len}-"));
            }
            match req.send().await {
                Ok(r) if (r.status().is_server_error() || r.status().as_u16() == 429) && attempt + 1 < MAX_HTTP_RETRIES => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(500 * (1u64 << attempt))).await;
                }
                Ok(r) => break r,
                Err(e) if attempt + 1 < MAX_HTTP_RETRIES => {
                    let _ = e;
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(500 * (1u64 << attempt))).await;
                }
                Err(e) => return Err(format!("Network error: {e}")),
            }
        }
    };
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

fn build_download_client(
    locked_bdix_scope: Option<&(UrlOrigin, Option<String>)>,
) -> Result<Client, String> {
    if let Some(scope) = locked_bdix_scope.cloned() {
        let redirect_policy = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("Too many redirects");
            }
            let target = attempt.url();
            if target.scheme() == "http"
                && attempt
                    .previous()
                    .last()
                    .is_some_and(|prev| prev.scheme() == "https")
            {
                return attempt.error("Blocked HTTPS to HTTP redirect downgrade");
            }
            if let Err(msg) = validate_download_url(target.as_str(), "redirect url", Some(&scope)) {
                return attempt.error(msg);
            }
            attempt.follow()
        });
        Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(redirect_policy)
            .dns_resolver(SsrfSafeDnsResolver::bdix_lan())
            .build()
            .map_err(|e| format!("HTTP client error: {e}"))
    } else {
        Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(public_redirect_policy(5))
            .dns_resolver(SsrfSafeDnsResolver::public_only())
            .build()
            .map_err(|e| format!("HTTP client error: {e}"))
    }
}

fn build_header_map(headers: &HashMap<String, String>) -> HeaderMap {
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
    header_map
}

fn pick_best_hls_variant(manifest: &str, base_url: &reqwest::Url) -> Option<String> {
    let mut best_bw: u64 = 0;
    let mut best_url: Option<String> = None;
    let mut pending_bw: Option<u64> = None;
    for raw_line in manifest.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let bw = rest
                .split(',')
                .find_map(|part| part.trim().strip_prefix("BANDWIDTH="))
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(0);
            pending_bw = Some(bw);
        } else if !line.starts_with('#') {
            if let Some(bw) = pending_bw.take() {
                if let Ok(joined) = base_url.join(line) {
                    if best_url.is_none() || bw > best_bw {
                        best_bw = bw;
                        best_url = Some(joined.to_string());
                    }
                }
            }
        }
    }
    best_url
}

async fn run_hls_download_loop(
    app: &AppHandle,
    db: &crate::storage::Database,
    item: &mut DownloadItem,
    headers: &HashMap<String, String>,
    cancel_flag: &Arc<AtomicBool>,
    locked_bdix_scope: Option<&(UrlOrigin, Option<String>)>,
) -> Result<bool, String> {
    let valid_url = validate_download_url(&item.source_url, "sourceUrl", locked_bdix_scope)?;
    let client = build_download_client(locked_bdix_scope)?;
    let header_map = build_header_map(headers);

    let mut manifest_url = reqwest::Url::parse(&valid_url)
        .map_err(|e| format!("Invalid HLS playlist URL: {e}"))?;
    let mut manifest_text = client
        .get(manifest_url.clone())
        .headers(header_map.clone())
        .send()
        .await
        .map_err(|e| format!("Failed to fetch HLS playlist: {e}"))?
        .error_for_status()
        .map_err(|e| format!("HLS playlist HTTP error: {e}"))?
        .text()
        .await
        .map_err(|e| format!("Failed to read HLS playlist: {e}"))?;

    if manifest_text.contains("#EXT-X-STREAM-INF") {
        let variant = pick_best_hls_variant(&manifest_text, &manifest_url)
            .ok_or_else(|| "Master HLS playlist contained no playable variants".to_string())?;
        let valid_variant = validate_download_url(&variant, "HLS variant URL", locked_bdix_scope)?;
        manifest_url = reqwest::Url::parse(&valid_variant)
            .map_err(|e| format!("Invalid HLS variant URL: {e}"))?;
        manifest_text = client
            .get(manifest_url.clone())
            .headers(header_map.clone())
            .send()
            .await
            .map_err(|e| format!("Failed to fetch HLS variant: {e}"))?
            .error_for_status()
            .map_err(|e| format!("HLS variant HTTP error: {e}"))?
            .text()
            .await
            .map_err(|e| format!("Failed to read HLS variant: {e}"))?;
    }

    if !manifest_text.contains("#EXT-X-ENDLIST") {
        return Err("Live HLS streams without #EXT-X-ENDLIST cannot be downloaded offline.".to_string());
    }
    if manifest_text
        .lines()
        .any(|l| l.starts_with("#EXT-X-KEY:") && !l.contains("METHOD=NONE"))
    {
        return Err("Encrypted HLS streams cannot be downloaded offline.".to_string());
    }

    let mut init_url: Option<String> = None;
    let mut target_duration: u64 = 10;
    let mut segments: Vec<(f64, String)> = Vec::new();
    let mut pending_dur = 6.0;

    for raw_line in manifest_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            if let Ok(d) = rest.trim().parse::<u64>() {
                target_duration = d.max(1);
            }
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            if let Some(idx) = rest.find("URI=\"") {
                let tail = &rest[idx + 5..];
                if let Some(end) = tail.find('"') {
                    if let Ok(joined) = manifest_url.join(&tail[..end]) {
                        let valid_init =
                            validate_download_url(joined.as_str(), "HLS init URL", locked_bdix_scope)?;
                        init_url = Some(valid_init);
                    }
                }
            }
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let num = rest.split(',').next().unwrap_or("6").trim();
            pending_dur = num.parse::<f64>().unwrap_or(6.0).max(0.1);
        } else if !line.starts_with('#') {
            if let Ok(joined) = manifest_url.join(line) {
                let valid_seg =
                    validate_download_url(joined.as_str(), "HLS segment URL", locked_bdix_scope)?;
                segments.push((pending_dur, valid_seg));
            }
        }
    }

    if segments.is_empty() {
        return Err("HLS playlist contained no downloadable segments.".to_string());
    }

    let index_path = PathBuf::from(&item.file_path);
    let dir = index_path
        .parent()
        .ok_or_else(|| "Invalid HLS output directory".to_string())?
        .to_path_buf();
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create HLS download dir: {e}"))?;

    let mut local_m3u8 = String::new();
    let has_init = init_url.is_some();
    let seg_ext = if has_init { "m4s" } else { "ts" };
    local_m3u8.push_str("#EXTM3U\n");
    local_m3u8.push_str(if has_init {
        "#EXT-X-VERSION:7\n"
    } else {
        "#EXT-X-VERSION:3\n"
    });
    local_m3u8.push_str(&format!("#EXT-X-TARGETDURATION:{target_duration}\n"));
    local_m3u8.push_str("#EXT-X-MEDIA-SEQUENCE:0\n");
    local_m3u8.push_str("#EXT-X-PLAYLIST-TYPE:VOD\n");

    let mut total_downloaded: u64 = 0;

    if let Some(ref map_url) = init_url {
        let init_path = dir.join("init.mp4");
        if let Ok(meta) = fs::metadata(&init_path) {
            if meta.len() > 0 {
                total_downloaded += meta.len();
            }
        } else {
            let bytes = client
                .get(map_url)
                .headers(header_map.clone())
                .send()
                .await
                .map_err(|e| format!("Failed to fetch HLS init segment: {e}"))?
                .error_for_status()
                .map_err(|e| format!("HLS init segment HTTP error: {e}"))?
                .bytes()
                .await
                .map_err(|e| format!("Failed reading HLS init segment: {e}"))?;
            fs::write(&init_path, &bytes).map_err(|e| format!("Disk write error: {e}"))?;
            total_downloaded += bytes.len() as u64;
        }
        local_m3u8.push_str("#EXT-X-MAP:URI=\"init.mp4\"\n");
    }

    let total_segs = segments.len();
    let mut last_emit = Instant::now();

    for (idx, (dur, seg_url)) in segments.iter().enumerate() {
        if cancel_flag.load(Ordering::SeqCst) {
            item.downloaded_bytes = total_downloaded;
            return Ok(true);
        }
        let seg_name = format!("seg_{idx:05}.{seg_ext}");
        let seg_path = dir.join(&seg_name);
        if let Ok(meta) = fs::metadata(&seg_path) {
            if meta.len() > 0 {
                total_downloaded = total_downloaded.saturating_add(meta.len());
                local_m3u8.push_str(&format!("#EXTINF:{dur:.3},\n{seg_name}\n"));
                continue;
            }
        }

        let mut last_err = String::new();
        let mut fetched: Option<Vec<u8>> = None;
        for attempt in 0..MAX_HTTP_RETRIES {
            match client.get(seg_url).headers(header_map.clone()).send().await {
                Ok(r) if r.status().is_success() => match r.bytes().await {
                    Ok(b) => {
                        fetched = Some(b.to_vec());
                        break;
                    }
                    Err(e) => last_err = format!("Segment {} read failed: {e}", idx + 1),
                },
                Ok(r) => {
                    let code = r.status().as_u16();
                    last_err = format!("Segment {} HTTP {code}", idx + 1);
                    if !matches!(code, 429 | 500..=599) {
                        break;
                    }
                }
                Err(e) => last_err = format!("Segment {} failed: {e}", idx + 1),
            }
            if attempt + 1 < MAX_HTTP_RETRIES {
                if cancel_flag.load(Ordering::SeqCst) {
                    item.downloaded_bytes = total_downloaded;
                    return Ok(true);
                }
                tokio::time::sleep(Duration::from_millis(350 * (1u64 << attempt))).await;
            }
        }
        let bytes = fetched.ok_or(last_err)?;
        fs::write(&seg_path, &bytes).map_err(|e| format!("Disk write error: {e}"))?;
        total_downloaded = total_downloaded.saturating_add(bytes.len() as u64);
        local_m3u8.push_str(&format!("#EXTINF:{dur:.3},\n{seg_name}\n"));

        item.downloaded_bytes = total_downloaded;
        let done = (idx + 1) as u64;
        item.total_bytes = (total_downloaded / done).saturating_mul(total_segs as u64);
        if last_emit.elapsed() >= Duration::from_millis(350) || idx + 1 == total_segs {
            let _ = db.upsert_download(item);
            let _ = app.emit(EVENT_DOWNLOAD_PROGRESS, &*item);
            last_emit = Instant::now();
        }
    }

    local_m3u8.push_str("#EXT-X-ENDLIST\n");
    fs::write(&index_path, local_m3u8.as_bytes())
        .map_err(|e| format!("Failed writing local HLS playlist: {e}"))?;
    item.downloaded_bytes = total_downloaded;
    item.total_bytes = total_downloaded;
    Ok(false)
}

pub fn recover_interrupted_downloads(db: &crate::storage::Database) {
    if let Ok(items) = db.list_downloads() {
        let mut recovered = 0usize;
        for mut item in items {
            if item.status == "downloading" || item.status == "queued" {
                item.status = "paused".to_string();
                item.error_msg = Some("Paused after app restart — click Resume to continue.".to_string());
                if db.upsert_download(&item).is_ok() {
                    recovered += 1;
                }
            }
        }
        if recovered > 0 {
            log_info("downloads", format!("Recovered {recovered} interrupted download(s) to paused"));
        }
    }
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
    let bdix_allowlist = state.providers.enabled_bdix_allowlist();
    let locked_bdix_scope = crate::proxy::match_bdix_allowlist(&payload.source_url, &bdix_allowlist);
    let valid_url =
        validate_download_url(&payload.source_url, "sourceUrl", locked_bdix_scope.as_ref())?;
    let dir = downloads_dir(&app)?;
    let id = Uuid::new_v4().to_string();
    let base_name = if let Some(ref ep) = payload.episode_key {
        format!("{}_{}", payload.title, ep)
    } else {
        payload.title.clone()
    };
    let file_path = if is_hls_url(&valid_url) {
        let folder = dir.join(format!("{}_{}", sanitize_filename(&base_name), &id[..8]));
        folder.join("index.m3u8")
    } else {
        let ext = infer_extension(&valid_url);
        let file_name = format!("{}_{}.{}", sanitize_filename(&base_name), &id[..8], ext);
        dir.join(file_name)
    };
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
        locked_bdix_scope,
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
    let bdix_allowlist = state.providers.enabled_bdix_allowlist();
    let locked_bdix_scope = crate::proxy::match_bdix_allowlist(&item.source_url, &bdix_allowlist);
    validate_download_url(&item.source_url, "sourceUrl", locked_bdix_scope.as_ref())?;
    spawn_download_task(
        app,
        state.db.clone(),
        state.downloads.clone(),
        item.clone(),
        headers,
        locked_bdix_scope,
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
        if p.file_name().and_then(|n| n.to_str()) == Some("index.m3u8") {
            if let Some(parent) = p.parent() {
                let _ = fs::remove_dir_all(parent);
            }
        } else if p.exists() {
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

    #[test]
    fn validates_download_urls_and_bdix_scope() {
        // Public URL passes without BDIX scope
        assert!(validate_download_url("https://cdn.example.com/video.mp4", "sourceUrl", None).is_ok());

        // Loopback, private, and metadata URLs rejected without BDIX scope
        assert!(validate_download_url("http://127.0.0.1/video.mp4", "sourceUrl", None).is_err());
        assert!(validate_download_url("http://172.16.50.7/DHAKA-FLIX-7/a.mkv", "sourceUrl", None).is_err());
        assert!(validate_download_url("http://169.254.169.254/latest/meta-data/", "sourceUrl", None).is_err());

        // Locked BDIX scope allows matching origin + prefix
        let scope = (
            ("http".to_string(), "172.16.50.7".to_string(), Some(80)),
            Some("/DHAKA-FLIX-7/".to_string()),
        );
        assert!(validate_download_url(
            "http://172.16.50.7/DHAKA-FLIX-7/Movies/Dune.mkv",
            "sourceUrl",
            Some(&scope)
        )
        .is_ok());

        // Rejects origin escape, prefix escape, traversal, and metadata/loopback even with scope
        assert!(validate_download_url(
            "http://172.16.50.8/DHAKA-FLIX-7/Movies/Dune.mkv",
            "sourceUrl",
            Some(&scope)
        )
        .is_err());
        assert!(validate_download_url(
            "http://172.16.50.7/OTHER/Movies/Dune.mkv",
            "sourceUrl",
            Some(&scope)
        )
        .is_err());
        assert!(validate_download_url(
            "http://172.16.50.7/DHAKA-FLIX-7/../../etc/passwd",
            "sourceUrl",
            Some(&scope)
        )
        .is_err());
        assert!(validate_download_url(
            "http://127.0.0.1/DHAKA-FLIX-7/a.mkv",
            "sourceUrl",
            Some(&scope)
        )
        .is_err());
    }
}
