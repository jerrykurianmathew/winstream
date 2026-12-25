pub mod parser;

use crate::diagnostics;
use crate::providers::native::{
    build_native_http_client, encode_query_value, parse_episode_key_pair, read_capped_text,
    NativeProviderExt,
};
use crate::providers::{
    MediaProvider, ProviderMediaDetails, ProviderMediaItem, ProviderStreamSource,
};
use async_trait::async_trait;
use parser::{
    generate_x_client_token, parse_captions_json, parse_details_json, parse_play_info_json,
    parse_resource_items_json, parse_search_json, placeholder_stream_count, sign_canonical_v2,
    MovieBoxSession, ParsedStreamEntry, PLACEHOLDER_ONLY_MESSAGE,
};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use reqwest::{Client, Response};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

const RETRY_STATUS_CODES: &[u16] = &[406, 407, 429, 500, 502, 503, 504];

#[derive(Clone)]
pub struct MovieBoxConfig {
    pub hosts: Vec<String>,
    pub signing_secret: Option<Vec<u8>>,
    pub user_agent: String,
    pub stream_referer: String,
    pub allow_private_hosts: bool,
}

impl MovieBoxConfig {
    pub fn from_env() -> Self {
        let hosts = std::env::var("WINSTREAM_MOVIEBOX_HOSTS")
            .ok()
            .map(|raw| {
                raw.split(',')
                    .map(|s| s.trim().trim_end_matches('/').to_string())
                    .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let signing_secret = std::env::var("WINSTREAM_MOVIEBOX_SECRET")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(|s| s.into_bytes());

        let user_agent = std::env::var("WINSTREAM_MOVIEBOX_USER_AGENT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| concat!("WinStream/", env!("CARGO_PKG_VERSION")).to_string());

        let stream_referer = std::env::var("WINSTREAM_MOVIEBOX_REFERER")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        Self {
            hosts,
            signing_secret,
            user_agent,
            stream_referer,
            allow_private_hosts: false,
        }
    }

    pub fn is_configured(&self) -> bool {
        !self.hosts.is_empty() && self.signing_secret.is_some()
    }
}

pub struct MovieBoxNativeProvider {
    client: Client,
    config: MovieBoxConfig,
    session: Arc<RwLock<Option<MovieBoxSession>>>,
    init_lock: Arc<tokio::sync::Mutex<()>>,
    active_host_idx: Arc<AtomicUsize>,
}

impl MovieBoxNativeProvider {
    pub fn from_env() -> Self {
        Self::new(MovieBoxConfig::from_env())
    }

    pub fn new(config: MovieBoxConfig) -> Self {
        let client = build_native_http_client(
            12,
            4,
            Some(&config.user_agent),
            config.allow_private_hosts,
            config.allow_private_hosts,
        );
        Self {
            client,
            config,
            session: Arc::new(RwLock::new(None)),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            active_host_idx: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn require_config(&self) -> Result<&[u8], String> {
        if self.config.hosts.is_empty() {
            return Err(
                "MovieBox requires WINSTREAM_MOVIEBOX_HOSTS and WINSTREAM_MOVIEBOX_SECRET (or configure a REST provider in providers.json)."
                    .to_string(),
            );
        }
        self.config.signing_secret.as_deref().ok_or_else(|| {
            "MovieBox requires WINSTREAM_MOVIEBOX_SECRET to sign requests (no secret is hardcoded in WinStream)."
                .to_string()
        })
    }

    fn build_headers(
        &self,
        secret: &[u8],
        method: &str,
        url: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
    ) -> Result<HeaderMap, String> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let accept = "application/json";
        let content_type = "application/json";
        let token_hdr = generate_x_client_token(ts);
        let sig_hdr = sign_canonical_v2(
            secret,
            method,
            Some(accept),
            Some(content_type),
            url,
            body,
            ts,
        )?;

        let mut headers = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(&self.config.user_agent) {
            headers.insert(USER_AGENT, v);
        }
        headers.insert(ACCEPT, HeaderValue::from_static(accept));
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
        if let Ok(v) = HeaderValue::from_str(&token_hdr) {
            headers.insert(HeaderName::from_static("x-client-token"), v);
        }
        if let Ok(v) = HeaderValue::from_str(&sig_hdr) {
            headers.insert(HeaderName::from_static("x-tr-signature"), v);
        }
        if let Some(tok) = auth_token {
            if let Ok(v) = HeaderValue::from_str(&format!("Bearer {tok}")) {
                headers.insert(AUTHORIZATION, v);
            }
        }
        Ok(headers)
    }

    fn absorb_x_user(&self, headers: &HeaderMap) {
        let Some(raw) = headers.get("x-user").and_then(|v| v.to_str().ok()) else {
            return;
        };
        let Ok(val) = serde_json::from_str::<Value>(raw) else {
            return;
        };
        let Some(token) = val
            .get("token")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
        else {
            return;
        };
        let uid = val.get("uid").or_else(|| val.get("userId")).and_then(parser::value_id_str);
        let next = MovieBoxSession::from_token(token.to_string(), uid);
        if let Ok(mut guard) = self.session.write() {
            let stale = match (&*guard, next.expires_at) {
                (Some(cur), Some(new_exp)) => cur.expires_at.is_some_and(|c| new_exp < c),
                _ => false,
            };
            if !stale {
                *guard = Some(next);
            }
        }
    }

    async fn ensure_session(&self, secret: &[u8]) -> Result<String, String> {
        if let Ok(guard) = self.session.read() {
            if let Some(sess) = guard.as_ref().filter(|s| s.is_valid()) {
                return Ok(sess.token.clone());
            }
        }
        let _lock = self.init_lock.lock().await;
        if let Ok(guard) = self.session.read() {
            if let Some(sess) = guard.as_ref().filter(|s| s.is_valid()) {
                return Ok(sess.token.clone());
            }
        }
        let val = self
            .request_hosts(
                secret,
                "POST",
                "/wefeed-mobile-bff/user-api/visitor-login",
                Some("{}"),
                None,
            )
            .await?;
        let token = val
            .get("token")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| "MovieBox visitor login response missing token".to_string())?;
        let uid = val.get("uid").or_else(|| val.get("userId")).and_then(parser::value_id_str);
        let sess = MovieBoxSession::from_token(token.to_string(), uid);
        let tok = sess.token.clone();
        if let Ok(mut guard) = self.session.write() {
            *guard = Some(sess);
        }
        Ok(tok)
    }

    async fn request_json(&self, method: &str, path: &str, body: Option<&str>) -> Result<Value, String> {
        let secret = self.require_config()?;
        let token = self.ensure_session(secret).await?;
        match self.request_hosts(secret, method, path, body, Some(&token)).await {
            Err(err) if err.contains("HTTP 401") || err.contains("HTTP 403") => {
                if let Ok(mut guard) = self.session.write() {
                    if guard.as_ref().is_some_and(|s| s.token == token) {
                        *guard = None;
                    }
                }
                let refreshed = self.ensure_session(secret).await?;
                self.request_hosts(secret, method, path, body, Some(&refreshed))
                    .await
            }
            other => other,
        }
    }

    async fn request_hosts(
        &self,
        secret: &[u8],
        method: &str,
        path: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
    ) -> Result<Value, String> {
        let start = self.active_host_idx.load(Ordering::Relaxed);
        let total = self.config.hosts.len();
        let mut last_err = String::from("All MovieBox hosts failed");

        for i in 0..total {
            if i > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            }
            let idx = (start + i) % total;
            let url = format!("{}{path}", self.config.hosts[idx]);
            let headers = self.build_headers(secret, method, &url, body, auth_token)?;

            let mut req = match method {
                "POST" => self.client.post(&url),
                _ => self.client.get(&url),
            }
            .headers(headers);
            if let Some(b) = body {
                req = req.body(b.to_string());
            }

            match req.send().await {
                Ok(resp) => {
                    self.absorb_x_user(resp.headers());
                    let status = resp.status().as_u16();
                    if RETRY_STATUS_CODES.contains(&status) {
                        self.active_host_idx.store((idx + 1) % total, Ordering::Relaxed);
                        last_err = format!("MovieBox returned HTTP {status}");
                        continue;
                    }
                    self.active_host_idx.store(idx, Ordering::Relaxed);
                    return parse_api_response(resp).await;
                }
                Err(err) => {
                    diagnostics::log_warn("moviebox", format!("host {idx} failed: {err}"));
                    self.active_host_idx.store((idx + 1) % total, Ordering::Relaxed);
                    last_err = format!("MovieBox request failed: {err}");
                }
            }
        }
        Err(last_err)
    }

    async fn get_json(&self, path: &str) -> Result<Value, String> {
        self.request_json("GET", path, None).await
    }

    async fn post_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        let raw = serde_json::to_string(body).map_err(|e| format!("JSON encode failed: {e}"))?;
        self.request_json("POST", path, Some(&raw)).await
    }
}

async fn parse_api_response(resp: Response) -> Result<Value, String> {
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("MovieBox returned HTTP {}", status.as_u16()));
    }
    let text = read_capped_text(resp, 16 * 1024 * 1024).await?;
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid MovieBox JSON response: {e}"))?;
    Ok(val.get("data").cloned().unwrap_or(val))
}

fn push_unique_entry(
    entries: &mut Vec<ParsedStreamEntry>,
    seen_base_urls: &mut HashSet<String>,
    candidate: ParsedStreamEntry,
) {
    let base = candidate
        .source
        .url
        .split('?')
        .next()
        .unwrap_or(&candidate.source.url)
        .to_string();
    let cand_has_cookie = candidate
        .source
        .headers
        .keys()
        .any(|k| k.eq_ignore_ascii_case("cookie"));
    if !seen_base_urls.insert(base.clone()) {
        if cand_has_cookie {
            if let Some(existing) = entries.iter_mut().find(|e| {
                !e.source
                    .headers
                    .keys()
                    .any(|k| k.eq_ignore_ascii_case("cookie"))
                    && e.source.url.split('?').next().unwrap_or(&e.source.url) == base
            }) {
                *existing = candidate;
            }
        }
        return;
    }
    entries.push(candidate);
}

#[async_trait]
impl MediaProvider for MovieBoxNativeProvider {
    fn id(&self) -> &str {
        "moviebox"
    }

    fn name(&self) -> &str {
        "MovieBox"
    }

    fn kind(&self) -> &str {
        "native"
    }

    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let body = json!({
            "keyword": trimmed,
            "page": 1,
            "perPage": 15,
            "subjectType": 0
        });
        let val = self
            .post_json("/wefeed-mobile-bff/subject-api/search/v2", &body)
            .await?;
        Ok(parse_search_json(&val))
    }

    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String> {
        let enc = encode_query_value(media_id);
        let mut details = self
            .get_json(&format!("/wefeed-mobile-bff/subject-api/get?subjectId={enc}"))
            .await?;
        let stype = details
            .get("subjectType")
            .or_else(|| details.get("stype"))
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(1);
        if stype == 2 {
            if let Ok(season_info) = self
                .get_json(&format!(
                    "/wefeed-mobile-bff/subject-api/season-info?subjectId={enc}"
                ))
                .await
            {
                if let Value::Object(ref mut map) = details {
                    map.insert("seasons".to_string(), season_info);
                }
            }
        }
        parse_details_json(&details)
    }

    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let (season, episode) = parse_episode_key_pair(episode_id);
        let enc = encode_query_value(media_id);
        let play_path = if season == 0 && episode == 0 {
            format!("/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={enc}")
        } else {
            format!(
                "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={enc}&se={season}&ep={episode}"
            )
        };
        let resource_path = format!(
            "/wefeed-mobile-bff/subject-api/resource/v2?subjectId={enc}&page=1&perPage=20&all=0&startPosition=1&endPosition=1&pagerMode=2&resolution=0&se={season}&epFrom={episode}&epTo={episode}&isVip=true"
        );

        let (play_res, res_res) = tokio::join!(self.get_json(&play_path), self.get_json(&resource_path));

        let mut entries: Vec<ParsedStreamEntry> = Vec::new();
        let mut seen = HashSet::new();
        let mut placeholders = 0usize;
        let mut play_err = None;

        match play_res {
            Ok(payload) => {
                placeholders += placeholder_stream_count(&payload);
                for entry in parse_play_info_json(
                    &payload,
                    &self.config.stream_referer,
                    Some(&self.config.user_agent),
                    self.config.allow_private_hosts,
                ) {
                    push_unique_entry(&mut entries, &mut seen, entry);
                }
            }
            Err(err) => {
                play_err = Some(err);
            }
        }

        if let Ok(res_payload) = res_res {
            let (found, notices) = parse_resource_items_json(
                &res_payload,
                season,
                episode,
                Some(&self.config.user_agent),
                self.config.allow_private_hosts,
            );
            for entry in found {
                push_unique_entry(&mut entries, &mut seen, entry);
            }
            for (rid, fail_url) in notices.into_iter().take(4) {
                placeholders += 1;
                let recover_path = format!(
                    "/wefeed-mobile-bff/subject-api/resource-position/v2?subjectId={enc}&resourceId={}&failUrl={}&failCode=404&resourceNum=0&isVip=true",
                    encode_query_value(&rid),
                    encode_query_value(&fail_url)
                );
                if let Ok(recovered_payload) = self.get_json(&recover_path).await {
                    let (recovered, _) = parse_resource_items_json(
                        &recovered_payload,
                        season,
                        episode,
                        Some(&self.config.user_agent),
                        self.config.allow_private_hosts,
                    );
                    for entry in recovered {
                        if entry.resource_id.as_deref() == Some(rid.as_str()) {
                            push_unique_entry(&mut entries, &mut seen, entry);
                        }
                    }
                }
            }
        }

        if entries.is_empty() {
            if placeholders > 0 {
                return Err(PLACEHOLDER_ONLY_MESSAGE.to_string());
            }
            if let Some(err) = play_err {
                return Err(err);
            }
            return Err("MovieBox returned no playable stream sources.".to_string());
        }

        if let Some(first_rid) = entries.iter().find_map(|e| e.resource_id.as_deref()).map(ToString::to_string) {
            if let Ok(caps_payload) = self
                .get_json(&format!(
                    "/wefeed-mobile-bff/subject-api/get-ext-captions?subjectId={enc}&resourceId={}",
                    encode_query_value(&first_rid)
                ))
                .await
            {
                let subs = parse_captions_json(&caps_payload);
                if !subs.is_empty() {
                    for entry in &mut entries {
                        if entry.source.subtitles.is_empty() {
                            entry.source.subtitles = subs.clone();
                        }
                    }
                }
            }
        }

        entries.sort_by(|a, b| {
            b.resolution
                .cmp(&a.resolution)
                .then_with(|| b.size_bytes.cmp(&a.size_bytes))
        });

        Ok(entries.into_iter().map(|e| e.source).collect())
    }
}

impl NativeProviderExt for MovieBoxNativeProvider {
    fn is_configured(&self) -> bool {
        self.config.is_configured()
    }

    fn runtime_note(&self) -> Option<String> {
        if self.config.is_configured() {
            Some(format!("{} configured host(s)", self.config.hosts.len()))
        } else {
            Some("Set WINSTREAM_MOVIEBOX_HOSTS and WINSTREAM_MOVIEBOX_SECRET (or use providers.json).".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn unconfigured_moviebox_returns_actionable_error() {
        let provider = MovieBoxNativeProvider::new(MovieBoxConfig {
            hosts: Vec::new(),
            signing_secret: None,
            user_agent: "WinStreamTest/1.0".to_string(),
            stream_referer: String::new(),
            allow_private_hosts: false,
        });
        assert!(!provider.is_configured());
        let err = provider.search("dune").await.expect_err("must require config");
        assert!(err.contains("WINSTREAM_MOVIEBOX_HOSTS"));
    }

    #[tokio::test]
    async fn moviebox_mock_server_search_details_and_streams() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..8 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("visitor-login") {
                    r#"{"data":{"token":"hdr.eyJ1c2VySWQiOiI3IiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#
                } else if first_line.contains("search/v2") {
                    r#"{"data":{"results":[{"subjects":[{"subjectId":"99","title":"Arrival","subjectType":1,"releaseDate":"2016-11-11"}]}]}}"#
                } else if first_line.contains("play-info/v2") {
                    r#"{"data":{"streams":[{"id":"r1","url":"https://cdn.example.com/arrival.mp4","resolutions":"1080","codecName":"HEVC","size":1200000000,"signCookie":"Edge=1"}]}}"#
                } else if first_line.contains("resource/v2") {
                    r#"{"data":{"list":[]}}"#
                } else if first_line.contains("get-ext-captions") {
                    r#"{"data":{"extCaptions":[{"url":"https://cdn.example.com/en.srt","lanName":"English","size":12000}]}}"#
                } else {
                    r#"{"data":{"subject":{"subjectId":"99","title":"Arrival","subjectType":1}}}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider = MovieBoxNativeProvider::new(MovieBoxConfig {
            hosts: vec![format!("http://{addr}")],
            signing_secret: Some(b"test-secret".to_vec()),
            user_agent: "WinStreamTest/1.0".to_string(),
            stream_referer: "https://ref.example.com".to_string(),
            allow_private_hosts: true,
        });
        assert!(provider.is_configured());
        let items = provider.search("arrival").await.expect("search");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Arrival");

        let details = provider.get_details("99").await.expect("details");
        assert_eq!(details.id, "99");

        let streams = provider.get_streams("99", None).await.expect("streams");
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://cdn.example.com/arrival.mp4");
        assert_eq!(streams[0].subtitles.len(), 1);
        assert_eq!(streams[0].subtitles[0].lang, "English");
    }
}
