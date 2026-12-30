use crate::error::AppError;
use crate::providers::native::{
    extract_url_origin, has_path_traversal, is_allowed_bdix_url, SsrfSafeDnsResolver, UrlOrigin,
};
use crate::repo::{sanitize_headers, validate_public_http_url};
use reqwest::Client;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OnceCell, RwLock};
use url::Url;
use uuid::Uuid;

const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const FALLBACK_PLAYER_USER_AGENT: &str = "Lavf/60.16.100";
const MAX_M3U8_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
struct ProxySession {
    headers: Vec<(String, String)>,
    http: Client,
    http_relaxed: Client,
    created_at: Instant,
    default_target: String,
    default_convert_srt: bool,
    locked_bdix_scope: Option<(UrlOrigin, Option<String>)>,
}

pub struct StreamProxy {
    sessions: Arc<RwLock<HashMap<String, ProxySession>>>,
    local_files: Arc<RwLock<HashMap<String, PathBuf>>>,
    port: Arc<OnceCell<u16>>,
}

fn build_session_client(allow_bdix: bool) -> Client {
    let resolver = if allow_bdix {
        SsrfSafeDnsResolver::bdix_lan()
    } else {
        SsrfSafeDnsResolver::public_only()
    };
    Client::builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(resolver)
        .http1_only()
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn build_relaxed_session_client(allow_bdix: bool) -> Client {
    let resolver = if allow_bdix {
        SsrfSafeDnsResolver::bdix_lan()
    } else {
        SsrfSafeDnsResolver::public_only()
    };
    Client::builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(resolver)
        .http1_only()
        .tcp_nodelay(true)
        .danger_accept_invalid_certs(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| Client::new())
}

pub(crate) fn match_bdix_allowlist(
    raw_url: &str,
    allowlist: &[(UrlOrigin, Option<String>)],
) -> Option<(UrlOrigin, Option<String>)> {
    if !is_allowed_bdix_url(raw_url, false) || has_path_traversal(raw_url) {
        return None;
    }
    let parsed = Url::parse(raw_url.trim()).ok()?;
    let origin = extract_url_origin(&parsed)?;
    allowlist
        .iter()
        .find(|(allowed_origin, share_prefix)| {
            allowed_origin == &origin
                && share_prefix
                    .as_deref()
                    .is_none_or(|prefix| parsed.path().starts_with(prefix))
        })
        .cloned()
}

fn validate_session_target(
    raw_url: &str,
    field_name: &str,
    prev_scheme: Option<&str>,
    locked_bdix_scope: Option<&(UrlOrigin, Option<String>)>,
) -> Result<String, String> {
    validate_session_target_inner(raw_url, field_name, prev_scheme, locked_bdix_scope, false)
}

fn validate_session_target_inner(
    raw_url: &str,
    field_name: &str,
    prev_scheme: Option<&str>,
    locked_bdix_scope: Option<&(UrlOrigin, Option<String>)>,
    allow_loopback_for_test: bool,
) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if let Some((allowed_origin, share_prefix)) = locked_bdix_scope {
        if !is_allowed_bdix_url(trimmed, allow_loopback_for_test) || has_path_traversal(trimmed) {
            return Err(format!("{field_name} violates BDIX safety checks"));
        }
        let parsed = Url::parse(trimmed).map_err(|e| format!("{field_name} is invalid: {e}"))?;
        if prev_scheme == Some("https") && parsed.scheme() == "http" {
            return Err(format!("{field_name} cannot downgrade from https to http"));
        }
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
        let valid = validate_public_http_url(trimmed, field_name)?;
        if prev_scheme == Some("https") {
            let parsed = Url::parse(&valid).map_err(|e| format!("{field_name} is invalid: {e}"))?;
            if parsed.scheme() == "http" {
                return Err(format!("{field_name} cannot downgrade from https to http"));
            }
        }
        Ok(valid)
    }
}

impl StreamProxy {
    pub fn new() -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            local_files: Arc::new(RwLock::new(HashMap::new())),
            port: Arc::new(OnceCell::new()),
        }
    }

    pub async fn register_local_file(&self, path: &std::path::Path) -> Result<String, AppError> {
        let port = self.ensure_running().await?;
        let token = Uuid::new_v4().simple().to_string();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| matches!(e.as_str(), "mp4" | "mkv" | "webm" | "m4v" | "m3u8" | "ts"))
            .unwrap_or_else(|| "mp4".to_string());
        {
            let mut guard = self.local_files.write().await;
            if guard.len() >= 64 {
                guard.clear();
            }
            if ext == "m3u8" {
                let dir = path.parent().unwrap_or(path).to_path_buf();
                guard.insert(token.clone(), dir);
            } else {
                guard.insert(token.clone(), path.to_path_buf());
            }
        }
        if ext == "m3u8" {
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("index.m3u8");
            Ok(format!("http://127.0.0.1:{port}/f/{token}/{fname}"))
        } else {
            Ok(format!("http://127.0.0.1:{port}/f/{token}.{ext}"))
        }
    }

    async fn ensure_running(&self) -> Result<u16, AppError> {
        let port_ref = self
            .port
            .get_or_try_init(|| async {
                let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|e| {
                    AppError::MpvSpawnFailed {
                        message: format!("Failed to bind local stream proxy: {e}"),
                    }
                })?;
                let local_port = listener
                    .local_addr()
                    .map_err(|e| AppError::MpvSpawnFailed {
                        message: format!("Failed to read proxy port: {e}"),
                    })?
                    .port();

                let sessions = self.sessions.clone();
                let local_files = self.local_files.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        let Ok((stream, _)) = listener.accept().await else {
                            continue;
                        };
                        let sess = sessions.clone();
                        let files = local_files.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = handle_connection(stream, local_port, sess, files).await;
                        });
                    }
                });

                Ok::<u16, AppError>(local_port)
            })
            .await?;

        Ok(*port_ref)
    }

    #[cfg(test)]
    pub async fn register_stream(
        &self,
        stream_url: &str,
        headers: Option<&HashMap<String, String>>,
        convert_srt: bool,
    ) -> Result<String, AppError> {
        self.register_stream_with_bdix_allowlist(stream_url, headers, convert_srt, &[])
            .await
    }

    pub async fn register_stream_with_bdix_allowlist(
        &self,
        stream_url: &str,
        headers: Option<&HashMap<String, String>>,
        convert_srt: bool,
        bdix_allowlist: &[(UrlOrigin, Option<String>)],
    ) -> Result<String, AppError> {
        let (valid_url, locked_bdix_scope) = match validate_public_http_url(stream_url, "streamUrl") {
            Ok(public_url) => (public_url, None),
            Err(public_err) => {
                if let Some(scope) = match_bdix_allowlist(stream_url, bdix_allowlist) {
                    (stream_url.trim().to_string(), Some(scope))
                } else {
                    return Err(AppError::InvalidStreamUrl { reason: public_err });
                }
            }
        };

        let clean_headers = if let Some(h) = headers {
            sanitize_headers(h).map_err(|reason| AppError::InvalidStreamUrl { reason })?
        } else {
            Vec::new()
        };

        let is_mpd = Url::parse(&valid_url)
            .ok()
            .is_some_and(|u| u.path().to_ascii_lowercase().ends_with(".mpd"));
        let allow_bdix = locked_bdix_scope.is_some();
        let port = self.ensure_running().await?;
        let token = Uuid::new_v4().simple().to_string();
        let session_client = build_session_client(allow_bdix);
        let relaxed_client = build_relaxed_session_client(allow_bdix);
        let now = Instant::now();

        {
            let mut guard = self.sessions.write().await;
            if guard.len() >= 64 {
                let mut entries: Vec<(String, Instant)> = guard
                    .iter()
                    .map(|(k, v)| (k.clone(), v.created_at))
                    .collect();
                entries.sort_by_key(|(_, ts)| *ts);
                let remove_count = guard.len().saturating_sub(31);
                for (old_key, _) in entries.into_iter().take(remove_count) {
                    guard.remove(&old_key);
                }
            }
            guard.insert(
                token.clone(),
                ProxySession {
                    headers: clean_headers,
                    http: session_client,
                    http_relaxed: relaxed_client,
                    created_at: now,
                    default_target: valid_url,
                    default_convert_srt: convert_srt,
                    locked_bdix_scope,
                },
            );
        }

        let short_url = if convert_srt {
            format!("http://127.0.0.1:{port}/s/{token}.vtt")
        } else if is_mpd {
            format!("http://127.0.0.1:{port}/s/{token}/__manifest__.mpd")
        } else {
            format!("http://127.0.0.1:{port}/s/{token}")
        };
        Ok(short_url)
    }
}

pub fn parse_short_proxy_path(raw_path: &str) -> Option<(&str, Option<&str>)> {
    let rest = raw_path.strip_prefix("/s/")?;
    let path_only = rest.split('?').next().unwrap_or(rest);
    if let Some((tok_part, sub_with_leading)) = path_only.split_once('/') {
        let token = tok_part.split('.').next().unwrap_or("").trim();
        if token.is_empty() {
            return None;
        }
        let full_sub_start = tok_part.len() + 1;
        let subpath = &rest[full_sub_start..];
        let clean_sub = if sub_with_leading.is_empty() {
            None
        } else {
            Some(subpath)
        };
        Some((token, clean_sub))
    } else {
        let token = path_only.split('.').next().unwrap_or("").trim();
        if token.is_empty() {
            None
        } else {
            Some((token, None))
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn parse_short_proxy_token(raw_path: &str) -> Option<&str> {
    parse_short_proxy_path(raw_path).map(|(tok, _)| tok)
}

fn allowed_cors_origin(origin: Option<&str>) -> Option<&'static str> {
    match origin?.trim().to_ascii_lowercase().as_str() {
        "http://tauri.localhost" => Some("http://tauri.localhost"),
        "https://tauri.localhost" => Some("https://tauri.localhost"),
        "tauri://localhost" => Some("tauri://localhost"),
        "http://localhost:1420" => Some("http://localhost:1420"),
        "http://127.0.0.1:1420" => Some("http://127.0.0.1:1420"),
        _ => None,
    }
}

fn cors_headers(origin: Option<&str>) -> String {
    match allowed_cors_origin(origin) {
        Some(allowed) => format!(
            "Access-Control-Allow-Origin: {allowed}\r\nVary: Origin\r\nAccess-Control-Allow-Private-Network: true\r\n"
        ),
        None => "Access-Control-Allow-Private-Network: true\r\n".to_string(),
    }
}

async fn serve_local_file(
    writer: &mut tokio::io::WriteHalf<TcpStream>,
    file_path: &PathBuf,
    is_head: bool,
    range_header: Option<&str>,
    origin_header: Option<&str>,
) -> std::io::Result<()> {
    let meta = match std::fs::metadata(file_path) {
        Ok(m) if m.is_file() => m,
        _ => {
            write_simple_response(writer, 404, "Not Found", "Local media file missing").await?;
            return Ok(());
        }
    };
    let total_len = meta.len();
    let content_type = match file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        Some("m4v") | Some("m4s") => "video/mp4",
        Some("m3u8") => "application/vnd.apple.mpegurl",
        Some("ts") => "video/mp2t",
        _ => "video/mp4",
    };

    let (status_line, start, end) = if let Some(rh) = range_header {
        if let Some(spec) = rh.strip_prefix("bytes=") {
            let mut parts = spec.split('-');
            let s_str = parts.next().unwrap_or("").trim();
            let e_str = parts.next().unwrap_or("").trim();
            let parsed_start = s_str.parse::<u64>().ok();
            let parsed_end = e_str.parse::<u64>().ok();
            let (s, e) = match (parsed_start, parsed_end) {
                (Some(s), Some(e)) => (s, e.min(total_len.saturating_sub(1))),
                (Some(s), None) => (s, total_len.saturating_sub(1)),
                (None, Some(suffix)) => {
                    (total_len.saturating_sub(suffix), total_len.saturating_sub(1))
                }
                _ => (0, total_len.saturating_sub(1)),
            };
            if total_len == 0 || s >= total_len || s > e {
                let cors = cors_headers(origin_header);
                let header = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\n{cors}Connection: close\r\n\r\n"
                );
                writer.write_all(header.as_bytes()).await?;
                finish_writer(writer).await?;
                return Ok(());
            }
            ("206 Partial Content", s, e)
        } else {
            ("200 OK", 0, total_len.saturating_sub(1))
        }
    } else {
        ("200 OK", 0, total_len.saturating_sub(1))
    };

    let content_len = if total_len == 0 { 0 } else { end - start + 1 };
    let cors = cors_headers(origin_header);
    let mut header = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {content_len}\r\n{cors}Connection: close\r\n"
    );
    if status_line.starts_with("206") {
        header.push_str(&format!("Content-Range: bytes {start}-{end}/{total_len}\r\n"));
    }
    header.push_str("\r\n");
    writer.write_all(header.as_bytes()).await?;

    if !is_head && content_len > 0 {
        let mut file = std::fs::File::open(file_path)?;
        file.seek(SeekFrom::Start(start))?;
        let mut remaining = content_len;
        let mut buf = vec![0u8; 64 * 1024];
        while remaining > 0 {
            let want = (remaining as usize).min(buf.len());
            let read = file.read(&mut buf[..want])?;
            if read == 0 {
                break;
            }
            if writer.write_all(&buf[..read]).await.is_err() {
                break;
            }
            remaining -= read as u64;
        }
    }
    finish_writer(writer).await?;
    Ok(())
}

pub fn build_proxy_url(port: u16, token: &str, target_url: &str, convert_srt: bool) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(target_url.as_bytes()).collect();
    if convert_srt {
        format!("http://127.0.0.1:{port}/stream?token={token}&url={encoded}&srt=1")
    } else {
        format!("http://127.0.0.1:{port}/stream?token={token}&url={encoded}")
    }
}

async fn handle_connection(
    stream: TcpStream,
    port: u16,
    sessions: Arc<RwLock<HashMap<String, ProxySession>>>,
    local_files: Arc<RwLock<HashMap<String, PathBuf>>>,
) -> std::io::Result<()> {
    let (read_half, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(read_half);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).await? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");

    let mut range_header: Option<String> = None;
    let mut origin_header: Option<String> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            if key.eq_ignore_ascii_case("range") {
                let val = v.trim();
                if !val.chars().any(|c| c.is_control()) {
                    range_header = Some(val.to_string());
                }
            } else if key.eq_ignore_ascii_case("origin") {
                let val = v.trim();
                if !val.chars().any(|c| c.is_control()) {
                    origin_header = Some(val.to_string());
                }
            }
        }
    }

    if method.eq_ignore_ascii_case("OPTIONS") {
        let cors = cors_headers(origin_header.as_deref());
        let resp = format!(
            "HTTP/1.1 204 No Content\r\n{cors}Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nAccess-Control-Allow-Headers: Range, Content-Type\r\nConnection: close\r\n\r\n"
        );
        writer.write_all(resp.as_bytes()).await?;
        finish_writer(&mut writer).await?;
        return Ok(());
    }

    let is_head = method.eq_ignore_ascii_case("HEAD");
    if !method.eq_ignore_ascii_case("GET") && !is_head {
        write_simple_response(&mut writer, 405, "Method Not Allowed", "Method Not Allowed").await?;
        return Ok(());
    }

    if let Some(rest) = raw_path.split('?').next().unwrap_or(raw_path).strip_prefix("/f/") {
        if let Some((tok, subfile)) = rest.split_once('/') {
            let safe_sub = !subfile.is_empty()
                && !subfile.contains("..")
                && subfile
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
            if !safe_sub {
                write_simple_response(&mut writer, 400, "Bad Request", "Invalid local filename")
                    .await?;
                return Ok(());
            }
            let dir_opt = {
                let guard = local_files.read().await;
                guard.get(tok.trim()).cloned()
            };
            let Some(dir_path) = dir_opt else {
                write_simple_response(&mut writer, 404, "Not Found", "Local media token not found")
                    .await?;
                return Ok(());
            };
            let target = dir_path.join(subfile);
            return serve_local_file(&mut writer, &target, is_head, range_header.as_deref(), origin_header.as_deref()).await;
        }
        let token = rest.split(['.', '/']).next().unwrap_or("").trim();
        let file_opt = {
            let guard = local_files.read().await;
            guard.get(token).cloned()
        };
        let Some(file_path) = file_opt else {
            write_simple_response(&mut writer, 404, "Not Found", "Local media token not found")
                .await?;
            return Ok(());
        };
        return serve_local_file(&mut writer, &file_path, is_head, range_header.as_deref(), origin_header.as_deref()).await;
    }

    let (token_val, session, valid_target, convert_srt) =
        if let Some((short_tok, subpath)) = parse_short_proxy_path(raw_path) {
            let sess_opt = {
                let guard = sessions.read().await;
                guard.get(short_tok).cloned()
            };
            let Some(sess) = sess_opt else {
                write_simple_response(&mut writer, 403, "Forbidden", "Invalid or expired proxy token")
                    .await?;
                return Ok(());
            };
            let target = match subpath {
                None | Some("__manifest__.mpd") => {
                    let Ok(t) = validate_session_target(
                        &sess.default_target,
                        "streamUrl",
                        None,
                        sess.locked_bdix_scope.as_ref(),
                    ) else {
                        write_simple_response(&mut writer, 400, "Bad Request", "Invalid or disallowed target URL")
                            .await?;
                        return Ok(());
                    };
                    t
                }
                Some(rel) => {
                    if rel.contains("..") || rel.contains('\\') || has_path_traversal(rel) {
                        write_simple_response(&mut writer, 400, "Bad Request", "Invalid segment path")
                            .await?;
                        return Ok(());
                    }
                    let Ok(base) = Url::parse(&sess.default_target) else {
                        write_simple_response(&mut writer, 400, "Bad Request", "Invalid base target URL")
                            .await?;
                        return Ok(());
                    };
                    let Ok(resolved) = base.join(rel) else {
                        write_simple_response(&mut writer, 400, "Bad Request", "Invalid relative segment URL")
                            .await?;
                        return Ok(());
                    };
                    let Ok(t) = validate_session_target(
                        resolved.as_str(),
                        "streamSegment",
                        Some(base.scheme()),
                        sess.locked_bdix_scope.as_ref(),
                    ) else {
                        write_simple_response(&mut writer, 400, "Bad Request", "Invalid or disallowed segment URL")
                            .await?;
                        return Ok(());
                    };
                    t
                }
            };
            let srt_flag = sess.default_convert_srt;
            (short_tok.to_string(), sess, target, srt_flag)
        } else {
            let Some(query_str) = raw_path.split_once('?').map(|(_, q)| q) else {
                write_simple_response(&mut writer, 400, "Bad Request", "Missing query parameters")
                    .await?;
                return Ok(());
            };

            let mut token: Option<String> = None;
            let mut target_url: Option<String> = None;
            let mut srt_flag = false;

            for (k, v) in url::form_urlencoded::parse(query_str.as_bytes()) {
                match k.as_ref() {
                    "token" => token = Some(v.into_owned()),
                    "url" => target_url = Some(v.into_owned()),
                    "srt" => srt_flag = v == "1" || v == "true",
                    _ => {}
                }
            }

            let Some(tok) = token else {
                write_simple_response(&mut writer, 403, "Forbidden", "Missing proxy token").await?;
                return Ok(());
            };

            let sess_opt = {
                let guard = sessions.read().await;
                guard.get(&tok).cloned()
            };
            let Some(sess) = sess_opt else {
                write_simple_response(&mut writer, 403, "Forbidden", "Invalid or expired proxy token")
                    .await?;
                return Ok(());
            };

            let Some(raw_target) = target_url else {
                write_simple_response(&mut writer, 400, "Bad Request", "Missing target URL")
                    .await?;
                return Ok(());
            };

            let Ok(target) = validate_session_target(
                &raw_target,
                "url",
                None,
                sess.locked_bdix_scope.as_ref(),
            ) else {
                write_simple_response(&mut writer, 400, "Bad Request", "Invalid or disallowed target URL")
                    .await?;
                return Ok(());
            };

            (tok, sess, target, srt_flag)
        };

    let has_custom_ua = session
        .headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"));

    let (mut upstream, mut final_url) = match send_with_redirects(
        &session.http,
        &valid_target,
        is_head,
        &session.headers,
        range_header.as_deref(),
        DEFAULT_USER_AGENT,
        session.locked_bdix_scope.as_ref(),
    )
    .await
    {
        Ok(res) => res,
        Err(e) if is_tls_or_cert_error(&e) => {
            match send_with_redirects(
                &session.http_relaxed,
                &valid_target,
                is_head,
                &session.headers,
                range_header.as_deref(),
                DEFAULT_USER_AGENT,
                session.locked_bdix_scope.as_ref(),
            )
            .await
            {
                Ok(res) => res,
                Err(retry_err) => {
                    write_simple_response(&mut writer, 502, "Bad Gateway", &retry_err).await?;
                    return Ok(());
                }
            }
        }
        Err(e) => {
            write_simple_response(&mut writer, 502, "Bad Gateway", &e).await?;
            return Ok(());
        }
    };

    if upstream.status().as_u16() == 403 && !has_custom_ua {
        if let Ok((retry_resp, retry_url)) = send_with_redirects(
            &session.http,
            &valid_target,
            is_head,
            &session.headers,
            range_header.as_deref(),
            FALLBACK_PLAYER_USER_AGENT,
            session.locked_bdix_scope.as_ref(),
        )
        .await
        {
            upstream = retry_resp;
            final_url = retry_url;
        }
    }

    let status = upstream.status();
    let status_code = status.as_u16();
    let reason = status.canonical_reason().unwrap_or("OK");
    if !status.is_success() && !is_head {
        let server_hdr = upstream
            .headers()
            .get(reqwest::header::SERVER)
            .and_then(|v| v.to_str().ok());
        let diag = format_upstream_error_diagnostic(
            status_code,
            &final_url,
            server_hdr,
            &session.headers,
        );
        write_simple_response(&mut writer, status_code, reason, &diag).await?;
        return Ok(());
    }
    let content_type = upstream
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let content_range = upstream
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let has_compressed_encoding = upstream
        .headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|enc| {
            let lower = enc.to_ascii_lowercase();
            lower.contains("gzip") || lower.contains("deflate")
        });
    let content_length = if has_compressed_encoding {
        None
    } else {
        upstream.content_length()
    };

    let is_m3u8_hint = content_type.to_ascii_lowercase().contains("mpegurl")
        || final_url.path().to_ascii_lowercase().ends_with(".m3u8")
        || final_url.path().to_ascii_lowercase().ends_with(".m3u");

    let is_srt = convert_srt || final_url.path().to_ascii_lowercase().ends_with(".srt");

    if !is_head && is_m3u8_hint && status.is_success() {
        let text = match upstream.text().await {
            Ok(t) => t,
            Err(e) => {
                write_simple_response(&mut writer, 502, "Bad Gateway", &e.to_string()).await?;
                return Ok(());
            }
        };
        let rewritten = rewrite_m3u8_manifest(&text, &final_url, port, &token_val);
        write_m3u8_response(&mut writer, &rewritten).await?;
        finish_writer(&mut writer).await?;
        return Ok(());
    }

    if !is_head && is_srt && status.is_success() {
        let bytes = match upstream.bytes().await {
            Ok(b) => b,
            Err(e) => {
                write_simple_response(&mut writer, 502, "Bad Gateway", &e.to_string()).await?;
                return Ok(());
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        let vtt = if text.trim_start().starts_with("WEBVTT") {
            text.into_owned()
        } else {
            srt_to_webvtt(&text)
        };
        let cors = cors_headers(origin_header.as_deref());
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/vtt; charset=utf-8\r\nContent-Length: {}\r\n{cors}Connection: close\r\n\r\n",
            vtt.len()
        );
        writer.write_all(head.as_bytes()).await?;
        writer.write_all(vtt.as_bytes()).await?;
        finish_writer(&mut writer).await?;
        return Ok(());
    }

    let first_chunk = if !is_head && !is_m3u8_hint && !is_srt && status.is_success() {
        match upstream.chunk().await {
            Ok(chunk) => chunk,
            Err(e) => {
                write_simple_response(&mut writer, 502, "Bad Gateway", &e.to_string()).await?;
                return Ok(());
            }
        }
    } else {
        None
    };

    if let Some(first) = first_chunk.as_ref() {
        if looks_like_m3u8(first) {
            let mut buf = first.to_vec();
            while buf.len() <= MAX_M3U8_BYTES {
                match upstream.chunk().await {
                    Ok(Some(chunk)) => {
                        if buf.len() + chunk.len() > MAX_M3U8_BYTES {
                            write_simple_response(
                                &mut writer,
                                502,
                                "Bad Gateway",
                                "HLS manifest exceeded 8 MiB limit",
                            )
                            .await?;
                            return Ok(());
                        }
                        buf.extend_from_slice(&chunk);
                    }
                    Ok(None) => break,
                    Err(e) => {
                        write_simple_response(&mut writer, 502, "Bad Gateway", &e.to_string())
                            .await?;
                        return Ok(());
                    }
                }
            }
            let text = String::from_utf8_lossy(&buf);
            let rewritten = rewrite_m3u8_manifest(&text, &final_url, port, &token_val);
            write_m3u8_response(&mut writer, &rewritten).await?;
            finish_writer(&mut writer).await?;
            return Ok(());
        }
    }

    let cors = cors_headers(origin_header.as_deref());
    let mut head = format!(
        "HTTP/1.1 {status_code} {reason}\r\nContent-Type: {content_type}\r\n{cors}Access-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\nAccept-Ranges: bytes\r\nConnection: close\r\n"
    );
    if let Some(len) = content_length {
        head.push_str(&format!("Content-Length: {len}\r\n"));
    }
    if let Some(cr) = content_range {
        head.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    head.push_str("\r\n");

    writer.write_all(head.as_bytes()).await?;
    if !is_head {
        if let Some(first) = first_chunk {
            writer.write_all(&first).await?;
        }
        while let Ok(Some(chunk)) = upstream.chunk().await {
            if writer.write_all(&chunk).await.is_err() {
                break;
            }
        }
    }
    finish_writer(&mut writer).await?;
    Ok(())
}

async fn send_with_redirects(
    client: &Client,
    start_url: &str,
    is_head: bool,
    headers: &[(String, String)],
    range: Option<&str>,
    fallback_ua: &str,
    locked_bdix_scope: Option<&(UrlOrigin, Option<String>)>,
) -> Result<(reqwest::Response, Url), String> {
    let mut current_url =
        Url::parse(start_url).map_err(|e| format!("Invalid target URL: {e}"))?;

    for hop in 0..10 {
        let mut req_builder = if is_head {
            client.head(current_url.as_str())
        } else {
            client.get(current_url.as_str())
        };
        let mut has_ua = false;
        let mut has_accept = false;
        let mut has_accept_lang = false;
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("user-agent") {
                has_ua = true;
            } else if k.eq_ignore_ascii_case("accept") {
                has_accept = true;
            } else if k.eq_ignore_ascii_case("accept-language") {
                has_accept_lang = true;
            }
            req_builder = req_builder.header(k.as_str(), v.as_str());
        }
        if !has_ua {
            req_builder = req_builder.header("User-Agent", fallback_ua);
        }
        if !has_accept {
            req_builder = req_builder.header("Accept", "*/*");
        }
        if !has_accept_lang {
            req_builder = req_builder.header("Accept-Language", "en-US,en;q=0.9");
        }
        if let Some(r) = range {
            req_builder = req_builder.header("Range", r);
        }

        let resp = req_builder.send().await.map_err(|e| {
            format_reqwest_error(&e, current_url.host_str().unwrap_or("unknown"))
        })?;
        let code = resp.status().as_u16();
        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc_val) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            {
                if hop == 9 {
                    return Err("Too many upstream redirects".to_string());
                }
                let resolved = current_url
                    .join(loc_val.trim())
                    .map_err(|e| format!("Invalid redirect Location URL: {e}"))?;
                validate_session_target(
                    resolved.as_str(),
                    "redirect Location",
                    Some(current_url.scheme()),
                    locked_bdix_scope,
                )?;
                current_url = resolved;
                continue;
            }
        }
        return Ok((resp, current_url));
    }

    Err("Too many upstream redirects".to_string())
}

pub fn is_tls_or_cert_error(err_text: &str) -> bool {
    let lower = err_text.to_ascii_lowercase();
    [
        "certificate",
        "invalid peer",
        "unknownissuer",
        "unknown issuer",
        "self-signed",
        "self signed",
        "tls",
        "ssl",
        "handshake",
        "invalidcert",
        "invalid cert",
        "corruptmessage",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub fn format_reqwest_error(err: &reqwest::Error, host: &str) -> String {
    let mut causes = Vec::new();
    let mut cur: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(err);
    while let Some(source) = cur {
        let msg = source.to_string();
        let trimmed = msg.trim();
        if !trimmed.is_empty() && !causes.iter().any(|existing: &String| existing == trimmed) {
            causes.push(trimmed.to_string());
        }
        cur = source.source();
    }

    if !causes.is_empty() {
        format!("Upstream connection to {host} failed: {}", causes.join(" -> "))
    } else if err.is_timeout() {
        format!("Upstream connection to {host} timed out")
    } else if err.is_connect() {
        format!("Upstream connection to {host} failed during connect")
    } else {
        format!("Upstream request to {host} failed: {err}")
    }
}

pub fn format_upstream_error_diagnostic(
    status_code: u16,
    final_url: &Url,
    server_header: Option<&str>,
    headers: &[(String, String)],
) -> String {
    let host = final_url.host_str().unwrap_or("unknown");
    let mut details = Vec::new();
    if let Some(srv) = server_header.map(str::trim).filter(|s| !s.is_empty()) {
        details.push(format!("server: {srv}"));
    }
    if !headers.is_empty() {
        let keys: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
        details.push(format!("headers: {}", keys.join(", ")));
    }
    if details.is_empty() {
        format!("Upstream HTTP {status_code} from {host}")
    } else {
        format!(
            "Upstream HTTP {status_code} from {host} ({})",
            details.join(", ")
        )
    }
}

async fn finish_writer<W: AsyncWriteExt + Unpin>(writer: &mut W) -> std::io::Result<()> {
    writer.flush().await?;
    let _ = writer.shutdown().await;
    Ok(())
}

async fn write_m3u8_response<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    rewritten: &str,
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nAccess-Control-Allow-Private-Network: true\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        rewritten.len()
    );
    writer.write_all(head.as_bytes()).await?;
    writer.write_all(rewritten.as_bytes()).await
}

pub fn looks_like_m3u8(bytes: &[u8]) -> bool {
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let trimmed = stripped
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map_or(&[][..], |idx| &stripped[idx..]);
    trimmed.starts_with(b"#EXTM3U")
}

async fn write_simple_response<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    code: u16,
    reason: &str,
    body: &str,
) -> std::io::Result<()> {
    let payload = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Private-Network: true\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    writer.write_all(payload.as_bytes()).await?;
    finish_writer(writer).await
}

pub fn rewrite_m3u8_manifest(manifest: &str, base_url: &Url, port: u16, token: &str) -> String {
    let mut out = String::with_capacity(manifest.len() + 256);

    for raw_line in manifest.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();

        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }

        if trimmed.starts_with('#') {
            out.push_str(&rewrite_uri_attributes(line, base_url, port, token));
            out.push('\n');
            continue;
        }

        if let Ok(resolved) = base_url.join(trimmed) {
            out.push_str(&build_proxy_url(port, token, resolved.as_str(), false));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }

    out
}

fn rewrite_uri_attributes(line: &str, base_url: &Url, port: u16, token: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut rest = line;

    while let Some(idx) = rest.find("URI=\"") {
        let prefix_end = idx + 5;
        result.push_str(&rest[..prefix_end]);
        let after = &rest[prefix_end..];
        if let Some(end_quote) = after.find('"') {
            let uri_val = &after[..end_quote];
            if let Ok(resolved) = base_url.join(uri_val) {
                result.push_str(&build_proxy_url(port, token, resolved.as_str(), false));
            } else {
                result.push_str(uri_val);
            }
            result.push('"');
            rest = &after[end_quote + 1..];
        } else {
            result.push_str(after);
            rest = "";
        }
    }

    result.push_str(rest);
    result
}

pub fn srt_to_webvtt(srt: &str) -> String {
    let normalized = srt.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut out = String::from("WEBVTT\n\n");

    for raw_line in normalized.lines() {
        let trimmed = raw_line.trim();
        if trimmed.contains("-->") {
            out.push_str(&trimmed.replace(',', "."));
            out.push('\n');
        } else if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
            // Omit numeric SRT cue indices cleanly unless preceded by non-empty cue block
            continue;
        } else {
            out.push_str(raw_line);
            out.push('\n');
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_m3u8_segments_variants_and_uri_attributes() {
        let base = Url::parse("https://cdn.example.com/vod/master.m3u8").unwrap();
        let manifest = concat!(
            "#EXTM3U\n",
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aac\",NAME=\"English\",URI=\"audio/en.m3u8\"\n",
            "#EXT-X-KEY:METHOD=AES-128,URI=\"keys/key.bin\"\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=2000000\n",
            "1080p/index.m3u8\n",
            "#EXTINF:6.0,\n",
            "seg-001.ts\n",
        );

        let rewritten = rewrite_m3u8_manifest(manifest, &base, 45678, "tok123");
        assert!(rewritten.contains("http://127.0.0.1:45678/stream?token=tok123&url=https%3A%2F%2Fcdn.example.com%2Fvod%2Faudio%2Fen.m3u8"));
        assert!(rewritten.contains("http://127.0.0.1:45678/stream?token=tok123&url=https%3A%2F%2Fcdn.example.com%2Fvod%2Fkeys%2Fkey.bin"));
        assert!(rewritten.contains("\nhttp://127.0.0.1:45678/stream?token=tok123&url=https%3A%2F%2Fcdn.example.com%2Fvod%2F1080p%2Findex.m3u8\n"));
        assert!(rewritten.contains("\nhttp://127.0.0.1:45678/stream?token=tok123&url=https%3A%2F%2Fcdn.example.com%2Fvod%2Fseg-001.ts\n"));
    }

    #[test]
    fn converts_srt_subtitles_to_webvtt() {
        let srt = "\u{feff}1\r\n00:00:01,250 --> 00:00:04,500\r\nHello world!\r\n\r\n2\r\n00:00:05,000 --> 00:00:07,100\r\nLine two\r\n";
        let vtt = srt_to_webvtt(srt);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("00:00:01.250 --> 00:00:04.500"));
        assert!(vtt.contains("Hello world!"));
        assert!(vtt.contains("00:00:05.000 --> 00:00:07.100"));
    }

    #[test]
    fn detects_m3u8_prefix_with_optional_bom_and_whitespace() {
        assert!(looks_like_m3u8(b"#EXTM3U\n#EXT-X-VERSION:3\n"));
        assert!(looks_like_m3u8(b"\xEF\xBB\xBF#EXTM3U\r\n"));
        assert!(looks_like_m3u8(b"\xEF\xBB\xBF  \r\n\t#EXTM3U\n"));
        assert!(!looks_like_m3u8(b"\x00\x00\x00\x18ftypmp42"));
        assert!(!looks_like_m3u8(b"\x47\x40\x00\x10"));
    }

    #[test]
    fn formats_upstream_error_diagnostic_without_leaking_secrets() {
        let url = Url::parse("https://cdn.example.com/hls/master.m3u8?token=secret123").unwrap();
        let headers = vec![
            ("Referer".to_string(), "https://embed.example.com/".to_string()),
            ("Cookie".to_string(), "session=top_secret_cookie_value".to_string()),
        ];
        let diag = format_upstream_error_diagnostic(403, &url, Some("cloudflare"), &headers);
        assert_eq!(
            diag,
            "Upstream HTTP 403 from cdn.example.com (server: cloudflare, headers: Referer, Cookie)"
        );
        assert!(!diag.contains("top_secret_cookie_value"));
        assert!(!diag.contains("secret123"));
    }

    #[test]
    fn parses_short_proxy_route_tokens() {
        assert_eq!(parse_short_proxy_token("/s/abc123.vtt"), Some("abc123"));
        assert_eq!(parse_short_proxy_token("/s/abc123"), Some("abc123"));
        assert_eq!(parse_short_proxy_token("/s/abc123?foo=bar"), Some("abc123"));
        assert_eq!(parse_short_proxy_token("/stream?token=abc123"), None);
    }

    #[test]
    fn detects_tls_and_cert_errors_for_fallback() {
        assert!(is_tls_or_cert_error(
            "Upstream connection to cdn.example.com failed: invalid peer certificate: UnknownIssuer"
        ));
        assert!(is_tls_or_cert_error("tls handshake eof"));
        assert!(!is_tls_or_cert_error(
            "Upstream connection to cdn.example.com failed: dns error: failed to lookup address"
        ));
    }

    #[tokio::test]
    async fn proxy_enforces_public_ssrf_and_scopes_bdix_allowlist() {
        let proxy = StreamProxy::new();
        // Global register_stream must block loopback, metadata, and RFC1918.
        assert!(proxy.register_stream("http://127.0.0.1:8080/a.mp4", None, false).await.is_err());
        assert!(proxy
            .register_stream("http://169.254.169.254/latest/meta-data/", None, false)
            .await
            .is_err());
        assert!(proxy
            .register_stream("http://172.16.50.7/DHAKA-FLIX-7/Movies/Dune.mkv", None, false)
            .await
            .is_err());

        // Even if someone mistakenly put loopback/metadata into the allowlist, match rejects it.
        let bad_allow = vec![
            (("http".to_string(), "127.0.0.1".to_string(), Some(80)), None),
            (("http".to_string(), "169.254.169.254".to_string(), Some(80)), None),
        ];
        assert!(match_bdix_allowlist("http://127.0.0.1/secret", &bad_allow).is_none());
        assert!(match_bdix_allowlist("http://169.254.169.254/latest", &bad_allow).is_none());

        // Narrowly scoped DhakaFlix entry allows only matching origin + share prefix.
        let dhaka_origin = ("http".to_string(), "172.16.50.7".to_string(), Some(80));
        let allow = vec![(dhaka_origin.clone(), Some("/DHAKA-FLIX-7/".to_string()))];
        let scope = match_bdix_allowlist(
            "http://172.16.50.7/DHAKA-FLIX-7/Movies/Dune.mkv",
            &allow,
        )
        .expect("configured DhakaFlix URL must match");
        assert!(proxy
            .register_stream_with_bdix_allowlist(
                "http://172.16.50.7/DHAKA-FLIX-7/Movies/Dune.mkv",
                None,
                false,
                &allow
            )
            .await
            .is_ok());
        assert!(proxy
            .register_stream_with_bdix_allowlist(
                "http://172.16.50.7/OTHER/secret.mkv",
                None,
                false,
                &allow
            )
            .await
            .is_err());
        assert!(proxy
            .register_stream_with_bdix_allowlist(
                "http://172.16.50.7/DHAKA-FLIX-7/../secret.mkv",
                None,
                false,
                &allow
            )
            .await
            .is_err());
        assert!(proxy
            .register_stream_with_bdix_allowlist(
                "http://192.168.1.1/admin",
                None,
                false,
                &allow
            )
            .await
            .is_err());

        // Locked BDIX session cannot pivot to another origin, loopback, metadata, or traversal.
        assert!(validate_session_target(
            "http://172.16.50.7/DHAKA-FLIX-7/Movies/Dune2.mkv",
            "redirect Location",
            Some("http"),
            Some(&scope),
        )
        .is_ok());
        assert!(validate_session_target(
            "http://127.0.0.1/secret",
            "redirect Location",
            Some("http"),
            Some(&scope),
        )
        .is_err());
        assert!(validate_session_target(
            "http://169.254.169.254/latest",
            "redirect Location",
            Some("http"),
            Some(&scope),
        )
        .is_err());
        assert!(validate_session_target(
            "http://172.16.50.14/DHAKA-FLIX-14/other.mkv",
            "redirect Location",
            Some("http"),
            Some(&scope),
        )
        .is_err());
        assert!(validate_session_target(
            "http://172.16.50.7/OTHER/file.mkv",
            "redirect Location",
            Some("http"),
            Some(&scope),
        )
        .is_err());
        assert!(validate_session_target(
            "http://172.16.50.7/DHAKA-FLIX-7/../secret",
            "redirect Location",
            Some("http"),
            Some(&scope),
        )
        .is_err());
        assert!(validate_session_target_inner(
            "http://cdn.example.com/seg.ts",
            "redirect Location",
            Some("https"),
            None,
            false,
        )
        .is_err());
    }

    #[tokio::test]
    async fn dash_short_proxy_routes_manifest_and_relative_segments() {
        let proxy = StreamProxy::new();
        let mpd_proxy = proxy
            .register_stream("https://cdn.example.com/media/1/index.mpd", None, false)
            .await
            .expect("register mpd");
        assert!(mpd_proxy.ends_with("/__manifest__.mpd"));
        let path_part = Url::parse(&mpd_proxy).unwrap().path().to_string();
        let (tok, sub) = parse_short_proxy_path(&path_part).expect("parse manifest path");
        assert_eq!(sub, Some("__manifest__.mpd"));

        let seg_req = format!("/s/{tok}/video/seg_1.m4s?q=1");
        let (seg_tok, seg_sub) = parse_short_proxy_path(&seg_req).expect("parse segment path");
        assert_eq!(seg_tok, tok);
        assert_eq!(seg_sub, Some("video/seg_1.m4s?q=1"));
        assert!(parse_short_proxy_path("/s/abc123").is_some_and(|(t, s)| t == "abc123" && s.is_none()));
        assert!(parse_short_proxy_path("/s/abc123.vtt").is_some_and(|(t, s)| t == "abc123" && s.is_none()));
    }
}
