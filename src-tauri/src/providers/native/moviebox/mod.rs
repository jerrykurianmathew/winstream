pub mod parser;

use crate::diagnostics;
use crate::providers::configurable::decode_signing_key;
use crate::providers::native::{
    build_no_redirect_http_client, encode_query_value, is_public_https_or_http_url,
    parse_episode_key_pair, read_capped_text, verify_public_dns_host, NativeProviderExt,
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
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT,
};
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

const RETRY_STATUS_CODES: &[u16] = &[406, 407, 429, 500, 502, 503, 504];

pub const MOVIEBOX_ENV_VARS: &[&str] = &[
    "WINSTREAM_MOVIEBOX_HOSTS",
    "WINSTREAM_MOVIEBOX_SECRET",
    "WINSTREAM_MOVIEBOX_SECRET_ENCODING",
    "WINSTREAM_MOVIEBOX_USER_AGENT",
    "WINSTREAM_MOVIEBOX_REFERER",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovieBoxPersistedSettings {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub secret_encoding: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub stream_referer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovieBoxConfigStatus {
    pub configured: bool,
    pub config_source: String,
    pub has_secret: bool,
    pub secret_source: String,
    pub hosts: Vec<String>,
    pub secret_encoding: String,
    pub user_agent: String,
    pub stream_referer: String,
    pub env_vars: Vec<String>,
    pub requires_restart_for_env: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_error: Option<String>,
}

#[derive(Clone)]
pub struct MovieBoxConfig {
    pub hosts: Vec<String>,
    pub signing_secret: Option<Vec<u8>>,
    pub secret_encoding: String,
    pub user_agent: String,
    pub stream_referer: String,
    pub source: &'static str,
    pub secret_source: &'static str,
    pub config_error: Option<String>,
    pub allow_private_hosts: bool,
}

pub fn validate_moviebox_hosts(hosts: &[String], allow_private: bool) -> Result<Vec<String>, String> {
    let mut cleaned = Vec::new();
    for raw in hosts {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        if !is_public_https_or_http_url(trimmed, false, allow_private) {
            return Err(format!(
                "Invalid or unsafe MovieBox host '{trimmed}'. Must be a public http:// or https:// URL without credentials."
            ));
        }
        cleaned.push(trimmed.to_string());
    }
    Ok(cleaned)
}

pub fn validate_moviebox_referer(raw: &str, allow_private: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if !is_public_https_or_http_url(trimmed, false, allow_private) {
        return Err(format!(
            "Invalid MovieBox referer URL '{trimmed}'. Must be a public http:// or https:// URL."
        ));
    }
    Ok(trimmed.to_string())
}

pub fn normalize_secret_encoding(raw: Option<&str>) -> Result<String, String> {
    let clean = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("utf8")
        .to_ascii_lowercase();
    if clean != "utf8" && clean != "base64" {
        return Err(format!(
            "Unsupported MovieBox secret encoding '{clean}' (use 'utf8' or 'base64')."
        ));
    }
    Ok(clean)
}

impl MovieBoxConfig {
    pub fn resolve(
        ui_settings: Option<&MovieBoxPersistedSettings>,
        secret_store_value: Option<&str>,
    ) -> Self {
        let default_ua = concat!("WinStream/", env!("CARGO_PKG_VERSION")).to_string();

        let env_hosts_raw: Vec<String> = std::env::var("WINSTREAM_MOVIEBOX_HOSTS")
            .ok()
            .map(|r| r.split(',').map(|s| s.trim().to_string()).collect())
            .unwrap_or_default();
        let env_secret = std::env::var("WINSTREAM_MOVIEBOX_SECRET")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_encoding = std::env::var("WINSTREAM_MOVIEBOX_SECRET_ENCODING").ok();
        let env_ua = std::env::var("WINSTREAM_MOVIEBOX_USER_AGENT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_referer = std::env::var("WINSTREAM_MOVIEBOX_REFERER")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let ui_hosts_raw = ui_settings
            .map(|s| s.hosts.clone())
            .filter(|h| !h.is_empty());
        let raw_hosts = ui_hosts_raw.clone().unwrap_or_else(|| env_hosts_raw.clone());

        let mut config_error: Option<String> = None;
        let hosts = match validate_moviebox_hosts(&raw_hosts, false) {
            Ok(valid) => valid,
            Err(err) => {
                config_error = Some(err);
                Vec::new()
            }
        };

        let secret_encoding_raw = ui_settings
            .map(|s| s.secret_encoding.as_str())
            .filter(|s| !s.trim().is_empty())
            .or(env_encoding.as_deref());
        let secret_encoding = match normalize_secret_encoding(secret_encoding_raw) {
            Ok(enc) => enc,
            Err(err) => {
                if config_error.is_none() {
                    config_error = Some(err);
                }
                "utf8".to_string()
            }
        };

        let (raw_secret, secret_source) = match secret_store_value
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(s) => (Some(s.to_string()), "secretStore"),
            None => match env_secret {
                Some(s) => (Some(s), "env"),
                None => (None, "none"),
            },
        };

        let signing_secret = match raw_secret {
            Some(s) => match decode_signing_key(&s, Some(&secret_encoding)) {
                Ok(bytes) => Some(bytes),
                Err(err) => {
                    if config_error.is_none() {
                        config_error = Some(format!("Invalid MovieBox signing key: {err}"));
                    }
                    None
                }
            },
            None => None,
        };

        let user_agent = ui_settings
            .map(|s| s.user_agent.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(env_ua)
            .unwrap_or(default_ua);

        let referer_raw = ui_settings
            .map(|s| s.stream_referer.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(env_referer)
            .unwrap_or_default();
        let stream_referer = match validate_moviebox_referer(&referer_raw, false) {
            Ok(r) => r,
            Err(err) => {
                if config_error.is_none() {
                    config_error = Some(err);
                }
                String::new()
            }
        };

        let has_ui = ui_hosts_raw.is_some() || secret_source == "secretStore";
        let has_env = !env_hosts_raw.is_empty() || secret_source == "env";
        let source = if has_ui {
            "ui"
        } else if has_env {
            "env"
        } else {
            "unconfigured"
        };

        Self {
            hosts,
            signing_secret,
            secret_encoding,
            user_agent,
            stream_referer,
            source,
            secret_source,
            config_error,
            allow_private_hosts: false,
        }
    }

    pub fn is_configured(&self) -> bool {
        self.config_error.is_none() && !self.hosts.is_empty() && self.signing_secret.is_some()
    }
}

pub struct MovieBoxNativeProvider {
    client: Client,
    config: RwLock<MovieBoxConfig>,
    session: Arc<RwLock<Option<MovieBoxSession>>>,
    init_lock: Arc<tokio::sync::Mutex<()>>,
    active_host_idx: Arc<AtomicUsize>,
}

impl MovieBoxNativeProvider {
    pub fn new(config: MovieBoxConfig) -> Self {
        let client = build_no_redirect_http_client(12, 4, None, config.allow_private_hosts);
        Self {
            client,
            config: RwLock::new(config),
            session: Arc::new(RwLock::new(None)),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            active_host_idx: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn update_config(&self, next: MovieBoxConfig) {
        if let Ok(mut guard) = self.config.write() {
            *guard = next;
        }
        if let Ok(mut sess) = self.session.write() {
            *sess = None;
        }
        self.active_host_idx.store(0, Ordering::Relaxed);
    }

    pub fn config_snapshot(&self) -> MovieBoxConfig {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn status_snapshot(&self) -> MovieBoxConfigStatus {
        let cfg = self.config_snapshot();
        MovieBoxConfigStatus {
            configured: cfg.is_configured(),
            config_source: cfg.source.to_string(),
            has_secret: cfg.signing_secret.is_some(),
            secret_source: cfg.secret_source.to_string(),
            hosts: cfg.hosts,
            secret_encoding: cfg.secret_encoding,
            user_agent: cfg.user_agent,
            stream_referer: cfg.stream_referer,
            env_vars: MOVIEBOX_ENV_VARS.iter().map(|s| (*s).to_string()).collect(),
            requires_restart_for_env: true,
            config_error: cfg.config_error,
        }
    }

    fn require_config(&self) -> Result<MovieBoxConfig, String> {
        let cfg = self.config_snapshot();
        if let Some(err) = &cfg.config_error {
            return Err(err.clone());
        }
        if cfg.hosts.is_empty() || cfg.signing_secret.is_none() {
            return Err(
                "MovieBox-Compatible API (Custom) is not automatically connected to the public MovieBox service. Configure an authorized compatible API host and signing key in Plugins / Repos, or set WINSTREAM_MOVIEBOX_HOSTS and WINSTREAM_MOVIEBOX_SECRET and restart."
                    .to_string(),
            );
        }
        Ok(cfg)
    }

    fn build_headers(
        &self,
        cfg: &MovieBoxConfig,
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
        if let Ok(v) = HeaderValue::from_str(&cfg.user_agent) {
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
        let uid = val
            .get("uid")
            .or_else(|| val.get("userId"))
            .and_then(parser::value_id_str);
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

    async fn ensure_session(&self, cfg: &MovieBoxConfig, secret: &[u8]) -> Result<String, String> {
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
                cfg,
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
        let uid = val
            .get("uid")
            .or_else(|| val.get("userId"))
            .and_then(parser::value_id_str);
        let sess = MovieBoxSession::from_token(token.to_string(), uid);
        let tok = sess.token.clone();
        if let Ok(mut guard) = self.session.write() {
            *guard = Some(sess);
        }
        Ok(tok)
    }

    async fn request_json(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> Result<Value, String> {
        let cfg = self.require_config()?;
        let secret = cfg.signing_secret.clone().ok_or_else(|| {
            "MovieBox signing key is missing.".to_string()
        })?;
        let token = self.ensure_session(&cfg, &secret).await?;
        match self
            .request_hosts(&cfg, &secret, method, path, body, Some(&token))
            .await
        {
            Err(err) if err.contains("HTTP 401") || err.contains("HTTP 403") => {
                if let Ok(mut guard) = self.session.write() {
                    if guard.as_ref().is_some_and(|s| s.token == token) {
                        *guard = None;
                    }
                }
                let refreshed = self.ensure_session(&cfg, &secret).await?;
                self.request_hosts(&cfg, &secret, method, path, body, Some(&refreshed))
                    .await
            }
            other => other,
        }
    }

    async fn request_hosts(
        &self,
        cfg: &MovieBoxConfig,
        secret: &[u8],
        method: &str,
        path: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
    ) -> Result<Value, String> {
        let start = self.active_host_idx.load(Ordering::Relaxed);
        let total = cfg.hosts.len();
        let mut last_err = String::from("All MovieBox hosts failed");

        for i in 0..total {
            if i > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            }
            let idx = (start + i) % total;
            let url = format!("{}{path}", cfg.hosts[idx]);

            // Validate every outbound request URL before sending.
            if !is_public_https_or_http_url(&url, false, cfg.allow_private_hosts) {
                last_err = format!("Blocked unsafe MovieBox URL on host {idx}");
                continue;
            }
            if !cfg.allow_private_hosts {
                if let Err(err) = verify_public_dns_host(&url).await {
                    last_err = format!("Blocked MovieBox host {idx}: {err}");
                    continue;
                }
            }

            let headers = self.build_headers(cfg, secret, method, &url, body, auth_token)?;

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
                    let status = resp.status();
                    let code = status.as_u16();
                    if status.is_redirection() {
                        diagnostics::log_warn(
                            "moviebox",
                            format!("host {idx} returned redirect {code} (blocked)"),
                        );
                        self.active_host_idx
                            .store((idx + 1) % total, Ordering::Relaxed);
                        last_err = format!("MovieBox host redirected unexpectedly (HTTP {code})");
                        continue;
                    }
                    if RETRY_STATUS_CODES.contains(&code) {
                        self.active_host_idx
                            .store((idx + 1) % total, Ordering::Relaxed);
                        last_err = format!("MovieBox returned HTTP {code}");
                        continue;
                    }
                    self.active_host_idx.store(idx, Ordering::Relaxed);
                    return parse_api_response(resp).await;
                }
                Err(err) => {
                    diagnostics::log_warn("moviebox", format!("host {idx} failed: {err}"));
                    self.active_host_idx
                        .store((idx + 1) % total, Ordering::Relaxed);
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
        "MovieBox-Compatible API (Custom)"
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
        let cfg = self.require_config()?;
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

        let (play_res, res_res) =
            tokio::join!(self.get_json(&play_path), self.get_json(&resource_path));

        let mut entries: Vec<ParsedStreamEntry> = Vec::new();
        let mut seen = HashSet::new();
        let mut placeholders = 0usize;
        let mut play_err = None;

        match play_res {
            Ok(payload) => {
                placeholders += placeholder_stream_count(&payload);
                for entry in parse_play_info_json(
                    &payload,
                    &cfg.stream_referer,
                    Some(&cfg.user_agent),
                    cfg.allow_private_hosts,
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
                Some(&cfg.user_agent),
                cfg.allow_private_hosts,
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
                        Some(&cfg.user_agent),
                        cfg.allow_private_hosts,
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

        if let Some(first_rid) = entries
            .iter()
            .find_map(|e| e.resource_id.as_deref())
            .map(ToString::to_string)
        {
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
        self.config_snapshot().is_configured()
    }

    fn runtime_note(&self) -> Option<String> {
        let cfg = self.config_snapshot();
        if let Some(err) = cfg.config_error {
            return Some(format!("Config error: {err}"));
        }
        if cfg.is_configured() {
            let src = if cfg.source == "ui" {
                "SecretStore"
            } else {
                "env"
            };
            Some(format!("{} configured host(s) ({src})", cfg.hosts.len()))
        } else {
            Some(
                "Not configured. Requires an authorized compatible API endpoint & signing key — not automatically connected to the public MovieBox service (use Configure, or set WINSTREAM_MOVIEBOX_HOSTS / WINSTREAM_MOVIEBOX_SECRET + restart)."
                    .to_string(),
            )
        }
    }

    fn env_vars(&self) -> &'static [&'static str] {
        MOVIEBOX_ENV_VARS
    }

    fn config_source(&self) -> &'static str {
        self.config_snapshot().source
    }

    fn supports_ui_config(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn test_config(hosts: Vec<String>, secret: Option<Vec<u8>>, allow_private: bool) -> MovieBoxConfig {
        MovieBoxConfig {
            hosts,
            signing_secret: secret,
            secret_encoding: "utf8".to_string(),
            user_agent: "WinStreamTest/1.0".to_string(),
            stream_referer: "https://ref.example.com".to_string(),
            source: "ui",
            secret_source: "secretStore",
            config_error: None,
            allow_private_hosts: allow_private,
        }
    }

    #[test]
    fn rejects_unsafe_hosts_and_bad_secret_encoding() {
        assert!(validate_moviebox_hosts(&["http://127.0.0.1:8080".to_string()], false).is_err());
        assert!(validate_moviebox_hosts(&["http://169.254.169.254".to_string()], false).is_err());
        assert!(validate_moviebox_hosts(&["https://user:pass@api.example.com".to_string()], false).is_err());
        assert!(validate_moviebox_hosts(&["ftp://api.example.com".to_string()], false).is_err());
        assert!(validate_moviebox_hosts(&["https://api.example.com/".to_string()], false).is_ok());
        assert!(validate_moviebox_referer("http://127.0.0.1/ref", false).is_err());
        assert!(normalize_secret_encoding(Some("hex")).is_err());
        assert_eq!(normalize_secret_encoding(Some("base64")).unwrap(), "base64");
    }

    #[tokio::test]
    async fn unconfigured_moviebox_returns_actionable_error() {
        let provider = MovieBoxNativeProvider::new(test_config(Vec::new(), None, false));
        assert!(!provider.is_configured());
        let err = provider.search("dune").await.expect_err("must require config");
        assert!(err.contains("WINSTREAM_MOVIEBOX_HOSTS"));
    }

    #[tokio::test]
    async fn moviebox_blocks_redirects_to_prevent_token_leakage() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let resp = "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });
        let provider = MovieBoxNativeProvider::new(test_config(
            vec![format!("http://{addr}")],
            Some(b"test-secret".to_vec()),
            true,
        ));
        let err = provider.search("dune").await.expect_err("redirect must fail");
        assert!(err.contains("redirect"));
    }

    #[tokio::test]
    async fn moviebox_mock_server_session_refresh_placeholder_recovery_and_streams() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut search_calls = 0usize;
            for _ in 0..12 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (status, body) = if first_line.contains("visitor-login") {
                    (
                        "200 OK",
                        r#"{"data":{"token":"hdr.eyJ1c2VySWQiOiI3IiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#,
                    )
                } else if first_line.contains("search/v2") {
                    search_calls += 1;
                    if search_calls == 1 {
                        ("401 Unauthorized", r#"{"error":"expired"}"#)
                    } else {
                        (
                            "200 OK",
                            r#"{"data":{"results":[{"subjects":[{"subjectId":"99","title":"Arrival","subjectType":1,"releaseDate":"2016-11-11"}]}]}}"#,
                        )
                    }
                } else if first_line.contains("play-info/v2") {
                    (
                        "200 OK",
                        r#"{"data":{"streams":[{"id":"p1","url":"https://macdn.aoneroom.com/other/2026/10/10/notice.mp4","resolutions":"720"}]}}"#,
                    )
                } else if first_line.contains("resource/v2") {
                    (
                        "200 OK",
                        r#"{"data":{"list":[{"resourceId":"r1","se":0,"ep":0,"resourceLink":"https://macdn.aoneroom.com/other/2026/10/10/notice.mp4","resolution":1080}]}}"#,
                    )
                } else if first_line.contains("resource-position/v2") {
                    (
                        "200 OK",
                        r#"{"data":{"list":[{"resourceId":"r1","se":0,"ep":0,"resourceLink":"https://cdn.example.com/arrival-recovered.mp4","resolution":1080,"size":"1500000000"}]}}"#,
                    )
                } else if first_line.contains("get-ext-captions") {
                    (
                        "200 OK",
                        r#"{"data":{"extCaptions":[{"url":"https://cdn.example.com/en.srt","lanName":"English","size":12000}]}}"#,
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"data":{"subject":{"subjectId":"99","title":"Arrival","subjectType":1}}}"#,
                    )
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider = MovieBoxNativeProvider::new(test_config(
            vec![format!("http://{addr}")],
            Some(b"test-secret".to_vec()),
            true,
        ));
        assert!(provider.is_configured());
        let items = provider.search("arrival").await.expect("search refreshes token on 401");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Arrival");

        let details = provider.get_details("99").await.expect("details");
        assert_eq!(details.id, "99");

        let streams = provider.get_streams("99", None).await.expect("streams recovered");
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://cdn.example.com/arrival-recovered.mp4");
        assert_eq!(streams[0].subtitles.len(), 1);
        assert_eq!(streams[0].subtitles[0].lang, "English");
    }

    #[tokio::test]
    async fn moviebox_reports_placeholder_only_error_when_recovery_empty() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("visitor-login") {
                    r#"{"data":{"token":"hdr.eyJ1c2VySWQiOiI3IiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#
                } else if first_line.contains("play-info/v2") {
                    r#"{"data":{"streams":[{"url":"https://macdn.aoneroom.com/other/2026/10/10/notice.mp4"}]}}"#
                } else {
                    r#"{"data":{"list":[]}}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider = MovieBoxNativeProvider::new(test_config(
            vec![format!("http://{addr}")],
            Some(b"test-secret".to_vec()),
            true,
        ));
        let err = provider.get_streams("99", None).await.expect_err("placeholder only");
        assert_eq!(err, PLACEHOLDER_ONLY_MESSAGE);
    }

    #[tokio::test]
    async fn existing_moviebox_arc_switches_host_secret_encoding_ua_and_referer_live() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        use std::sync::Mutex;

        type CapturedRequests = Arc<Mutex<Vec<(String, String, String, String)>>>;

        async fn spawn_capture_server(
            tag: &'static str,
            captured: CapturedRequests,
        ) -> std::net::SocketAddr {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                for _ in 0..8 {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        break;
                    };
                    let mut buf = vec![0u8; 4096];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let first_line = req.lines().next().unwrap_or("").to_string();
                    let mut ua = String::new();
                    let mut sig = String::new();
                    for line in req.lines().skip(1) {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.eq_ignore_ascii_case("user-agent") {
                                ua = v.trim().to_string();
                            } else if k.eq_ignore_ascii_case("x-tr-signature") {
                                sig = v.trim().to_string();
                            }
                        }
                    }
                    captured
                        .lock()
                        .unwrap()
                        .push((tag.to_string(), first_line.clone(), ua, sig));

                    let body = if first_line.contains("visitor-login") {
                        r#"{"data":{"token":"hdr.eyJ1c2VySWQiOiJ7dGFnLnRyaW19IiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#
                            .replace("{tag.trim}", tag)
                    } else if first_line.contains("play-info/v2") {
                        format!(
                            r#"{{"data":{{"streams":[{{"id":"s1","url":"https://cdn.example.com/{tag}.mp4","resolutions":"1080"}}]}}}}"#
                        )
                    } else if first_line.contains("resource/v2") || first_line.contains("get-ext-captions") {
                        r#"{"data":{"list":[],"extCaptions":[]}}"#.to_string()
                    } else {
                        format!(
                            r#"{{"data":{{"results":[{{"subjects":[{{"subjectId":"1","title":"Movie {tag}","subjectType":1}}]}}]}}}}"#
                        )
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
            });
            addr
        }

        let captured = Arc::new(Mutex::new(Vec::new()));
        let addr_a = spawn_capture_server("A", captured.clone()).await;
        let addr_b = spawn_capture_server("B", captured.clone()).await;

        let provider = Arc::new(MovieBoxNativeProvider::new(MovieBoxConfig {
            hosts: vec![format!("http://{addr_a}")],
            signing_secret: Some(b"alpha-secret".to_vec()),
            secret_encoding: "utf8".to_string(),
            user_agent: "AgentA/1.0".to_string(),
            stream_referer: "https://ref-a.example/".to_string(),
            source: "ui",
            secret_source: "secretStore",
            config_error: None,
            allow_private_hosts: true,
        }));
        let media_arc: Arc<dyn MediaProvider> = provider.clone();

        let streams_a = media_arc.get_streams("1", None).await.expect("streams A");
        assert_eq!(streams_a[0].referer.as_deref(), Some("https://ref-a.example/"));
        assert_eq!(streams_a[0].user_agent.as_deref(), Some("AgentA/1.0"));
        assert!(streams_a[0].url.ends_with("/A.mp4"));

        // Update the SAME registered provider instance live to server B with base64-encoded key.
        let secret_b = decode_signing_key(&STANDARD.encode(b"beta-secret"), Some("base64")).unwrap();
        provider.update_config(MovieBoxConfig {
            hosts: vec![format!("http://{addr_b}")],
            signing_secret: Some(secret_b),
            secret_encoding: "base64".to_string(),
            user_agent: "AgentB/2.0".to_string(),
            stream_referer: "https://ref-b.example/".to_string(),
            source: "ui",
            secret_source: "secretStore",
            config_error: None,
            allow_private_hosts: true,
        });

        let streams_b = media_arc.get_streams("1", None).await.expect("streams B");
        assert_eq!(streams_b[0].referer.as_deref(), Some("https://ref-b.example/"));
        assert_eq!(streams_b[0].user_agent.as_deref(), Some("AgentB/2.0"));
        assert!(streams_b[0].url.ends_with("/B.mp4"));

        let log = captured.lock().unwrap().clone();
        let b_login = log
            .iter()
            .find(|(tag, line, _, _)| tag == "B" && line.contains("visitor-login"))
            .expect("session must be cleared so B receives visitor-login");
        assert_eq!(b_login.2, "AgentB/2.0");
        let ts_ms: u64 = b_login.3.split('|').next().unwrap().parse().unwrap();
        let expected_sig = sign_canonical_v2(
            b"beta-secret",
            "POST",
            Some("application/json"),
            Some("application/json"),
            &format!("http://{addr_b}/wefeed-mobile-bff/user-api/visitor-login"),
            Some("{}"),
            ts_ms,
        )
        .unwrap();
        let wrong_sig = sign_canonical_v2(
            b"alpha-secret",
            "POST",
            Some("application/json"),
            Some("application/json"),
            &format!("http://{addr_b}/wefeed-mobile-bff/user-api/visitor-login"),
            Some("{}"),
            ts_ms,
        )
        .unwrap();
        assert_eq!(b_login.3, expected_sig);
        assert_ne!(b_login.3, wrong_sig);

        // Clearing config immediately disables the existing Arc.
        provider.update_config(MovieBoxConfig {
            hosts: Vec::new(),
            signing_secret: None,
            secret_encoding: "utf8".to_string(),
            user_agent: String::new(),
            stream_referer: String::new(),
            source: "unconfigured",
            secret_source: "none",
            config_error: None,
            allow_private_hosts: false,
        });
        assert!(media_arc.search("dune").await.is_err());
    }
}
