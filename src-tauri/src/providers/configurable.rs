use crate::providers::config::{
    AuthConfig, EndpointSpec, FieldMappings, ProviderConfig, SigningConfig,
};
use crate::providers::{
    MediaProvider, ProviderDubVariant, ProviderEpisode, ProviderMediaDetails, ProviderMediaItem,
    ProviderStreamSource, ProviderSubtitleTrack,
};
use async_trait::async_trait;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use serde_json::Value;
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;

type HmacMd5 = Hmac<Md5>;
type HmacSha256 = Hmac<Sha256>;

struct CachedToken {
    token: String,
    expires_at: Instant,
}

enum DispatchError {
    Unauthorized(String),
    Other(String),
}

impl DispatchError {
    fn into_message(self) -> String {
        match self {
            Self::Unauthorized(msg) | Self::Other(msg) => msg,
        }
    }
}

pub fn generate_build_tag(prefix: &str, suffix: &str, ts_ms: &str, rand_suffix: u32) -> String {
    let ts_ms_num = ts_ms.parse::<u128>().unwrap_or(0);
    let stamp = format!(
        "{}{:03}000{}",
        ts_ms_num / 1000,
        ts_ms_num % 1000,
        rand_suffix % 1000
    );
    let hash = hex::encode(Md5::digest(format!("{prefix}{stamp}{suffix}").as_bytes()));
    format!("{stamp}.{hash}")
}

pub fn render_dynamic_header_value(
    template: &str,
    ts_secs: &str,
    ts_ms: &str,
    build_tag: Option<&str>,
) -> String {
    if !template.contains('{') {
        return template.to_string();
    }
    let mut out = template
        .replace("{timestamp}", ts_secs)
        .replace("{timestamp_ms}", ts_ms);
    if let Some(tag) = build_tag {
        out = out.replace("{build_tag}", tag);
    }
    if out.contains("{md5_timestamp}") {
        let md5_ts = hex::encode(Md5::digest(ts_ms.as_bytes()));
        out = out.replace("{md5_timestamp}", &md5_ts);
    }
    if out.contains("{md5_reversed_timestamp}") {
        let reversed: String = ts_ms.chars().rev().collect();
        let md5_rev = hex::encode(Md5::digest(reversed.as_bytes()));
        out = out.replace("{md5_reversed_timestamp}", &md5_rev);
    }
    out
}

fn current_timestamps() -> (String, String) {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    let secs = dur.as_secs().to_string();
    let ms = dur.as_millis().to_string();
    (secs, ms)
}

static PROVIDER_HTTP: OnceLock<Client> = OnceLock::new();

fn shared_http_client() -> Client {
    PROVIDER_HTTP
        .get_or_init(|| {
            let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 {
                    return attempt.error("Too many redirects");
                }
                if let Err(msg) =
                    crate::repo::validate_public_http_url(attempt.url().as_str(), "redirect url")
                {
                    return attempt.error(msg);
                }
                attempt.follow()
            });
            Client::builder()
                .cookie_store(true)
                .redirect(redirect_policy)
                .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
                .pool_max_idle_per_host(6)
                .tcp_nodelay(true)
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(15))
                .build()
                .unwrap_or_else(|_| Client::new())
        })
        .clone()
}

pub struct ConfigurableJsonProvider {
    config: ProviderConfig,
    token_cache: RwLock<Option<CachedToken>>,
}

impl ConfigurableJsonProvider {
    pub fn new(config: ProviderConfig) -> Self {
        Self {
            config,
            token_cache: RwLock::new(None),
        }
    }

    fn render_template(template: &str, vars: &[(&str, &str)], url_encode: bool) -> String {
        let mut out = template.to_string();
        for (key, value) in vars {
            let token = format!("{{{key}}}");
            let replacement = if url_encode {
                url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>()
            } else {
                (*value).to_string()
            };
            out = out.replace(&token, &replacement);
        }
        out
    }

    fn escape_json_value(raw: &str) -> String {
        let serialized = serde_json::to_string(raw).unwrap_or_else(|_| "\"\"".to_string());
        serialized
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or("")
            .to_string()
    }

    fn insert_dynamic_headers(
        map: &mut HeaderMap,
        source: &HashMap<String, String>,
        ts_secs: &str,
        ts_ms: &str,
        build_tag: Option<&str>,
    ) {
        for (k, v) in source {
            let resolved = render_dynamic_header_value(v, ts_secs, ts_ms, build_tag);
            if k.chars().any(char::is_control) || resolved.chars().any(char::is_control) {
                continue;
            }
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.trim().as_bytes()),
                HeaderValue::from_str(resolved.trim()),
            ) {
                map.insert(name, val);
            }
        }
    }

    fn split_path_and_query(rel: &str) -> (&str, &str) {
        match rel.split_once('?') {
            Some((p, q)) => (p, q),
            None => (rel, ""),
        }
    }

    async fn ensure_auth_token(
        &self,
        auth: &AuthConfig,
        force_refresh: bool,
    ) -> Result<String, String> {
        if !force_refresh {
            let guard = self.token_cache.read().await;
            if let Some(cached) = guard.as_ref() {
                if Instant::now() < cached.expires_at {
                    return Ok(cached.token.clone());
                }
            }
        }

        let auth_endpoint = EndpointSpec::Detailed {
            path: auth.path.clone(),
            method: Some(
                auth.method
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("POST")
                    .to_string(),
            ),
            body_template: auth.body_template.clone(),
            headers: None,
            skip_signing: auth.skip_signing,
        };

        let (_, json) = self
            .dispatch_json_with_fallback(&auth_endpoint, &[], auth.headers.as_ref(), None)
            .await
            .map_err(DispatchError::into_message)?;

        let token = extract_string(&json, &auth.token_json_path).ok_or_else(|| {
            format!(
                "Provider '{}' auth response missing token at '{}'.",
                self.config.id, auth.token_json_path
            )
        })?;

        let ttl_secs = auth.ttl_seconds.unwrap_or(1800).max(1);
        let mut guard = self.token_cache.write().await;
        *guard = Some(CachedToken {
            token: token.clone(),
            expires_at: Instant::now() + Duration::from_secs(ttl_secs),
        });

        Ok(token)
    }

    async fn fetch_json_with_fallback(
        &self,
        endpoint: &EndpointSpec,
        vars: &[(&str, &str)],
    ) -> Result<Value, String> {
        self.fetch_json_with_status(endpoint, vars)
            .await
            .map(|(_, val)| val)
    }

    async fn fetch_json_with_status(
        &self,
        endpoint: &EndpointSpec,
        vars: &[(&str, &str)],
    ) -> Result<(u16, Value), String> {
        // `skip_signing` controls only request-signature generation. It must not
        // disable provider authentication: dispatch_json_with_fallback already
        // checks the endpoint flag before applying a configured signature.
        if let Some(auth) = &self.config.auth {
            let token = self.ensure_auth_token(auth, false).await?;
            let prefix = auth.token_prefix.as_deref().unwrap_or("");
            let injected = (auth.inject_header.as_str(), format!("{prefix}{token}"));

            match self
                .dispatch_json_with_fallback(
                    endpoint,
                    vars,
                    None,
                    Some((injected.0, injected.1.as_str())),
                )
                .await
            {
                Ok(val) => Ok(val),
                Err(DispatchError::Unauthorized(_)) => {
                    {
                        let mut guard = self.token_cache.write().await;
                        *guard = None;
                    }
                    let fresh_token = self.ensure_auth_token(auth, true).await?;
                    let fresh_value = format!("{prefix}{fresh_token}");
                    self.dispatch_json_with_fallback(
                        endpoint,
                        vars,
                        None,
                        Some((auth.inject_header.as_str(), fresh_value.as_str())),
                    )
                    .await
                    .map_err(DispatchError::into_message)
                }
                Err(DispatchError::Other(msg)) => Err(msg),
            }
        } else {
            self.dispatch_json_with_fallback(endpoint, vars, None, None)
                .await
                .map_err(DispatchError::into_message)
        }
    }

    fn resolve_target_urls(&self, rendered_path: &str) -> Result<Vec<(String, String)>, String> {
        if rendered_path.starts_with("http://") || rendered_path.starts_with("https://") {
            let label = url::Url::parse(rendered_path)
                .ok()
                .map(|u| {
                    let host = u.host_str().unwrap_or(rendered_path);
                    format!("{}://{host}", u.scheme())
                })
                .unwrap_or_else(|| rendered_path.to_string());
            return Ok(vec![(label, rendered_path.to_string())]);
        }

        if self.config.hosts.is_empty() {
            return Err(format!(
                "Provider '{}' has no configured hosts in providers.json.",
                self.config.id
            ));
        }

        let mut targets = Vec::with_capacity(self.config.hosts.len());
        for raw_host in &self.config.hosts {
            let host = raw_host.trim().trim_end_matches('/');
            let full_url = if rendered_path.starts_with('/') {
                format!("{host}{rendered_path}")
            } else {
                format!("{host}/{rendered_path}")
            };
            targets.push((host.to_string(), full_url));
        }
        Ok(targets)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_request_headers(
        &self,
        endpoint: &EndpointSpec,
        method: &str,
        body_str: Option<&str>,
        extra_headers: Option<&HashMap<String, String>>,
        injected_auth: Option<(&str, &str)>,
        ts_secs: &str,
        ts_ms: &str,
    ) -> HeaderMap {
        let build_prefix = self
            .config
            .build_tag_prefix
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let build_suffix = self
            .config
            .build_tag_suffix
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let build_tag = if build_prefix.is_some() || build_suffix.is_some() {
            let rand_0_to_999 = (uuid::Uuid::new_v4().as_u128() % 1000) as u32;
            Some(generate_build_tag(
                build_prefix.unwrap_or(""),
                build_suffix.unwrap_or(""),
                ts_ms,
                rand_0_to_999,
            ))
        } else {
            None
        };
        let build_tag_ref = build_tag.as_deref();

        let mut headers = HeaderMap::new();
        Self::insert_dynamic_headers(
            &mut headers,
            &self.config.headers,
            ts_secs,
            ts_ms,
            build_tag_ref,
        );
        if let Some(ep_headers) = endpoint.headers() {
            Self::insert_dynamic_headers(&mut headers, ep_headers, ts_secs, ts_ms, build_tag_ref);
        }
        if let Some(extra) = extra_headers {
            Self::insert_dynamic_headers(&mut headers, extra, ts_secs, ts_ms, build_tag_ref);
        }
        if let Some((auth_hdr, auth_val)) = injected_auth {
            if !auth_hdr.chars().any(char::is_control)
                && !auth_val.chars().any(char::is_control)
            {
                if let (Ok(name), Ok(val)) = (
                    HeaderName::from_bytes(auth_hdr.trim().as_bytes()),
                    HeaderValue::from_str(auth_val.trim()),
                ) {
                    headers.insert(name, val);
                }
            }
        }

        if method.eq_ignore_ascii_case("POST")
            && body_str.is_some()
            && !headers.contains_key(reqwest::header::CONTENT_TYPE)
        {
            headers.insert(
                reqwest::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
        }
        headers
    }

    async fn dispatch_json_with_fallback(
        &self,
        endpoint: &EndpointSpec,
        vars: &[(&str, &str)],
        extra_headers: Option<&HashMap<String, String>>,
        injected_auth: Option<(&str, &str)>,
    ) -> Result<(u16, Value), DispatchError> {
        let raw_path = endpoint.path().trim();
        if raw_path.is_empty() {
            return Err(DispatchError::Other(format!(
                "Provider '{}' has an empty endpoint path.",
                self.config.id
            )));
        }

        let method = endpoint.method();
        let rendered_path = Self::render_template(raw_path, vars, true);
        let (path_only, query_only) = Self::split_path_and_query(&rendered_path);
        let targets = self
            .resolve_target_urls(&rendered_path)
            .map_err(DispatchError::Other)?;

        let body_str = endpoint.body_template().map(|tpl| {
            let escaped_vars: Vec<(&str, String)> = vars
                .iter()
                .map(|(k, v)| (*k, Self::escape_json_value(v)))
                .collect();
            let refs: Vec<(&str, &str)> = escaped_vars
                .iter()
                .map(|(k, v)| (*k, v.as_str()))
                .collect();
            Self::render_template(tpl, &refs, false)
        });

        let client = shared_http_client();
        let mut errors: Vec<String> = Vec::new();

        for (host, full_url) in targets {
            if !host.starts_with("http://") && !host.starts_with("https://") {
                errors.push(format!("{host}: invalid URL scheme"));
                continue;
            }

            let (ts_secs, ts_ms) = current_timestamps();
            let mut headers = self.build_request_headers(
                endpoint,
                method,
                body_str.as_deref(),
                extra_headers,
                injected_auth,
                &ts_secs,
                &ts_ms,
            );

            if !endpoint.skip_signing() {
                if let Some(sig_cfg) = &self.config.signing {
                    apply_signing_headers(
                        &mut headers,
                        sig_cfg,
                        method,
                        path_only,
                        query_only,
                        body_str.as_deref().unwrap_or(""),
                        &ts_secs,
                        &ts_ms,
                    )
                    .map_err(DispatchError::Other)?;
                }
            }

            let mut req = if method.eq_ignore_ascii_case("POST") {
                let mut builder = client.post(&full_url).headers(headers);
                if let Some(body) = &body_str {
                    builder = builder.body(body.clone());
                }
                builder
            } else {
                client.get(&full_url).headers(headers)
            };

            req = req.timeout(Duration::from_secs(12));

            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    errors.push(format!("{host}: {e}"));
                    continue;
                }
            };

            let status = resp.status();
            let code = status.as_u16();
            if code == 401 || code == 441 {
                let raw_body = resp.text().await.unwrap_or_default();
                let snippet = truncate_error_body(&raw_body, 200);
                let msg = if snippet.is_empty() {
                    format!("Provider '{}' returned HTTP {code} from {host}.", self.config.id)
                } else {
                    format!(
                        "Provider '{}' returned HTTP {code} from {host}: {snippet}",
                        self.config.id
                    )
                };
                return Err(DispatchError::Unauthorized(msg));
            }
            if code == 403 || status.is_server_error() {
                let raw_body = resp.text().await.unwrap_or_default();
                let snippet = truncate_error_body(&raw_body, 200);
                if snippet.is_empty() {
                    errors.push(format!("{host}: HTTP {code}"));
                } else {
                    errors.push(format!("{host}: HTTP {code} â€” {snippet}"));
                }
                continue;
            }
            if !status.is_success() {
                let raw_body = resp.text().await.unwrap_or_default();
                let snippet = truncate_error_body(&raw_body, 200);
                let msg = if snippet.is_empty() {
                    format!("Provider '{}' returned HTTP {code} from {host}.", self.config.id)
                } else {
                    format!(
                        "Provider '{}' returned HTTP {code} from {host}: {snippet}",
                        self.config.id
                    )
                };
                return Err(DispatchError::Other(msg));
            }

            let json = resp.json::<Value>().await.map_err(|e| {
                DispatchError::Other(format!(
                    "Provider '{}' returned invalid JSON from {host}: {e}",
                    self.config.id
                ))
            })?;
            return Ok((code, json));
        }

        Err(DispatchError::Other(format!(
            "All hosts failed for provider '{}': {}",
            self.config.id,
            errors.join(" | ")
        )))
    }

    fn default_header(&self, name: &str) -> Option<String> {
        self.config
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }

    fn map_media_item(&self, entry: &Value) -> Option<ProviderMediaItem> {
        let fm = &self.config.field_mappings;
        let id = extract_string(entry, &fm.id)
            .filter(|s| s != "0")
            .or_else(|| extract_string(entry, "subjectId").filter(|s| s != "0"))
            .or_else(|| extract_string(entry, "subject_id").filter(|s| s != "0"))
            .or_else(|| extract_string(entry, "id").filter(|s| s != "0"))?;
        let title = extract_string(entry, &fm.title)?;
        let poster = extract_string(entry, &fm.poster)
            .or_else(|| extract_string(entry, "cover.url"))
            .or_else(|| extract_string(entry, "cover"))
            .or_else(|| extract_string(entry, "poster"))
            .or_else(|| extract_string(entry, "image.url"))
            .unwrap_or_default();
        let media_type = extract_string(entry, &fm.media_type)
            .or_else(|| extract_string(entry, "subjectType"))
            .or_else(|| extract_string(entry, "subject_type"))
            .or_else(|| extract_string(entry, "type"))
            .map(|s| normalize_media_type(&s))
            .unwrap_or_else(|| "movie".to_string());
        let year = extract_i32(entry, &fm.year)
            .or_else(|| extract_i32(entry, "releaseDate"))
            .or_else(|| extract_i32(entry, "release_date"))
            .or_else(|| extract_i32(entry, "year"));

        let genres = extract_genres(entry);
        let section = extract_string(entry, "section");
        let language = extract_language(entry);

        Some(ProviderMediaItem {
            id,
            title,
            poster,
            media_type,
            year,
            genres,
            section,
            language,
        })
    }

    fn parse_captions_response(&self, json: &Value) -> Vec<ProviderSubtitleTrack> {
        let fm = &self.config.field_mappings;
        let mut arr_opt: Option<&Vec<Value>> = None;
        if let Some(custom_path) = fm
            .captions_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            arr_opt = extract_dot_path(json, custom_path).and_then(Value::as_array);
        }
        if arr_opt.is_none() {
            for candidate in [
                fm.subtitles.as_str(),
                "captions",
                "data.captions",
                "subtitles",
                "data.subtitles",
                "data",
            ] {
                if let Some(found) = extract_dot_path(json, candidate).and_then(Value::as_array) {
                    arr_opt = Some(found);
                    break;
                }
            }
        }
        if arr_opt.is_none() {
            arr_opt = json.as_array();
        }
        let Some(arr) = arr_opt else {
            return Vec::new();
        };

        let mut seen = std::collections::HashSet::new();
        let mut tracks = Vec::with_capacity(arr.len());
        for entry in arr {
            let Some(url) = extract_string(entry, &fm.subtitle_url)
                .or_else(|| extract_string(entry, "url"))
            else {
                continue;
            };
            if !url.starts_with("http://") && !url.starts_with("https://") {
                continue;
            }
            if !seen.insert(url.clone()) {
                continue;
            }
            let lang = extract_string(entry, &fm.subtitle_lang)
                .or_else(|| extract_string(entry, "lanName"))
                .or_else(|| extract_string(entry, "lang"))
                .or_else(|| extract_string(entry, "language"))
                .or_else(|| extract_string(entry, "label"))
                .unwrap_or_else(|| "und".to_string());
            tracks.push(ProviderSubtitleTrack { url, lang });
        }
        tracks
    }

    fn parse_feed_response(
        &self,
        status_code: u16,
        json: &Value,
    ) -> Result<Vec<ProviderMediaItem>, String> {
        let fm = &self.config.field_mappings;
        let mut items: Vec<ProviderMediaItem> = Vec::new();
        let mut seen_ids = std::collections::HashSet::new();
        let push_unique = |entry: &Value,
                           section_title: Option<&str>,
                           items: &mut Vec<ProviderMediaItem>,
                           seen_ids: &mut std::collections::HashSet<String>| {
            if let Some(mut item) = self.map_media_item(entry) {
                if item.section.is_none() {
                    item.section = section_title.map(str::to_string);
                }
                if seen_ids.insert(item.id.clone()) {
                    items.push(item);
                }
            }
        };

        // 1. Check explicit home_items path and common flat list paths
        let mut candidates: Vec<&str> = Vec::new();
        if let Some(home_path) = fm
            .home_items
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            candidates.push(home_path);
        }
        candidates.extend_from_slice(&[
            fm.search_items.as_str(),
            "results",
            "items",
            "movies",
            "series",
            "data.items",
            "data.results",
        ]);

        for path in candidates {
            if let Some(arr) = extract_dot_path(json, path).and_then(Value::as_array) {
                for entry in arr {
                    push_unique(entry, None, &mut items, &mut seen_ids);
                }
                if !items.is_empty() {
                    return Ok(items);
                }
            }
        }
        if let Some(arr) = json.as_array() {
            for entry in arr {
                push_unique(entry, None, &mut items, &mut seen_ids);
            }
            if !items.is_empty() {
                return Ok(items);
            }
        }

        // 2. Check sectioned home feeds (e.g. { sections: [{ items: [...] }] } or { data: { operatingList: [...] } })
        for sec_path in ["sections", "data.sections", "data.operatingList", "operatingList"] {
            if let Some(sections) = extract_dot_path(json, sec_path).and_then(Value::as_array) {
                for section in sections {
                    let section_title = section
                        .get("title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    for list_key in ["items", "subjects", "results", "subjectList"] {
                        if let Some(arr) = section.get(list_key).and_then(Value::as_array) {
                            for entry in arr {
                                push_unique(entry, section_title, &mut items, &mut seen_ids);
                            }
                        }
                    }
                }
                if !items.is_empty() {
                    return Ok(items);
                }
            }
        }

        // 3. Fallback: scan top-level object arrays (and `data` object arrays)
        for container in [Some(json), json.get("data")].into_iter().flatten() {
            if let Some(map) = container.as_object() {
                for val in map.values() {
                    if let Some(arr) = val.as_array() {
                        for entry in arr {
                            push_unique(entry, None, &mut items, &mut seen_ids);
                        }
                    }
                }
            }
        }

        if items.is_empty() {
            let snippet = truncate_error_body(&json.to_string(), 300);
            return Err(format!(
                "Provider '{}' feed (HTTP {status_code}) returned 0 items. Snippet: {snippet}",
                self.config.id
            ));
        }
        Ok(items)
    }

    fn parse_search_response(
        &self,
        status_code: u16,
        json: &Value,
    ) -> Result<Vec<ProviderMediaItem>, String> {
        let fm = &self.config.field_mappings;

        let arr = extract_dot_path(json, &fm.search_items)
            .and_then(Value::as_array)
            .or_else(|| json.as_array())
            .ok_or_else(|| {
                let snippet = truncate_error_body(&json.to_string(), 300);
                format!(
                    "Provider '{}' search (HTTP {status_code}) missing array at '{}'. Snippet: {snippet}",
                    self.config.id, fm.search_items
                )
            })?;

        if arr.is_empty() {
            let snippet = truncate_error_body(&json.to_string(), 300);
            return Err(format!(
                "Provider '{}' search (HTTP {status_code}) returned 0 items at '{}'. Snippet: {snippet}",
                self.config.id, fm.search_items
            ));
        }

        let mut items = Vec::with_capacity(arr.len());
        for entry in arr {
            let Some(id) = extract_string(entry, &fm.id) else {
                continue;
            };
            let Some(title) = extract_string(entry, &fm.title) else {
                continue;
            };
            let poster = extract_string(entry, &fm.poster).unwrap_or_default();
            let media_type = extract_string(entry, &fm.media_type)
                .map(|s| normalize_media_type(&s))
                .unwrap_or_else(|| "movie".to_string());
            let year = extract_i32(entry, &fm.year);
            let genres = extract_genres(entry);
            let section = extract_string(entry, "section");
            let language = extract_language(entry);

            items.push(ProviderMediaItem {
                id,
                title,
                poster,
                media_type,
                year,
                genres,
                section,
                language,
            });
        }

        if items.is_empty() {
            let first_snippet = arr
                .first()
                .map(|v| truncate_error_body(&v.to_string(), 300))
                .unwrap_or_default();
            return Err(format!(
                "Provider '{}' search (HTTP {status_code}) returned {} item(s) at '{}' but 0 matched id='{}' title='{}'. First item: {first_snippet}",
                self.config.id, arr.len(), fm.search_items, fm.id, fm.title
            ));
        }

        Ok(items)
    }

    fn extract_episodes_from_json(
        &self,
        root: &Value,
        details_obj: &Value,
    ) -> Vec<ProviderEpisode> {
        let fm = &self.config.field_mappings;
        let episodes: Vec<ProviderEpisode> = extract_dot_path(details_obj, &fm.episodes)
            .or_else(|| extract_dot_path(root, &fm.episodes))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|ep| {
                        let ep_id = extract_string(ep, &fm.episode_id)?;
                        let season = extract_u32(ep, &fm.season).unwrap_or(1);
                        let episode = extract_u32(ep, &fm.episode).unwrap_or(1);
                        let ep_title = extract_string(ep, &fm.episode_title)
                            .unwrap_or_else(|| format!("Episode {episode}"));
                        Some(ProviderEpisode {
                            id: ep_id,
                            season,
                            episode,
                            title: ep_title,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        if !episodes.is_empty() {
            return episodes;
        }
        expand_seasons_to_episodes(root, details_obj, fm)
    }

    fn parse_streams_response(
        &self,
        json: &Value,
        request_context: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let fm = &self.config.field_mappings;
        let req_info = request_context
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!(" [Request: {s}]"))
            .unwrap_or_default();

        let arr = extract_dot_path(json, &fm.streams)
            .and_then(Value::as_array)
            .or_else(|| json.as_array())
            .ok_or_else(|| {
                let snippet = truncate_error_body(&json.to_string(), 250);
                format!(
                    "Provider '{}' streams response missing array at '{}'.{req_info} Response snippet: {}",
                    self.config.id, fm.streams, snippet
                )
            })?;

        let default_referer = self.default_header("referer");
        let default_ua = self.default_header("user-agent");
        let cookie_field = fm
            .stream_cookie
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("signCookie");
        let headers_field = fm
            .stream_headers
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("headers");
        let format_field = fm
            .stream_format
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("format");
        let size_field = fm
            .stream_size_mb
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("size_mb");
        let excluded_formats: Vec<String> = fm
            .exclude_formats
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let min_size_mb = fm.min_size_mb.filter(|v| v.is_finite() && *v > 0.0);

        let mut sources = Vec::with_capacity(arr.len());
        let mut filtered_placeholders = 0usize;
        let mut filtered_streams = 0usize;
        for entry in arr {
            let Some(url) = extract_string(entry, &fm.stream_url) else {
                continue;
            };
            if !url.starts_with("http://") && !url.starts_with("https://") {
                continue;
            }
            if url.contains("80da52722ee7de7a4303290af6783424.mp4") || url.contains("/other/") {
                filtered_placeholders += 1;
                continue;
            }
            if !excluded_formats.is_empty() {
                if let Some(fmt) = extract_string(entry, format_field) {
                    let fmt_lower = fmt.to_ascii_lowercase();
                    if excluded_formats.iter().any(|ex| ex == &fmt_lower) {
                        filtered_streams += 1;
                        continue;
                    }
                }
            }
            if let Some(min_mb) = min_size_mb {
                if let Some(sz) = extract_f64(entry, size_field) {
                    if sz < min_mb {
                        filtered_streams += 1;
                        continue;
                    }
                }
            }
            let quality = extract_string(entry, &fm.quality).unwrap_or_else(|| "Auto".to_string());
            let mut referer =
                extract_string(entry, &fm.referer).or_else(|| default_referer.clone());
            let mut user_agent =
                extract_string(entry, &fm.user_agent).or_else(|| default_ua.clone());
            let cookie = extract_string(entry, cookie_field);

            let mut headers = HashMap::new();
            if let Some(ref r) = referer {
                headers.insert("Referer".to_string(), r.clone());
            }
            if let Some(ref ua) = user_agent {
                headers.insert("User-Agent".to_string(), ua.clone());
            }
            if let Some(obj) = extract_dot_path(entry, headers_field).and_then(Value::as_object) {
                for (k, v) in obj {
                    let key = k.trim();
                    if key.is_empty() {
                        continue;
                    }
                    let Some(val_str) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    if let Some(existing_key) = headers
                        .keys()
                        .find(|ek| ek.eq_ignore_ascii_case(key))
                        .cloned()
                    {
                        headers.remove(&existing_key);
                    }
                    headers.insert(key.to_string(), val_str.to_string());
                    if key.eq_ignore_ascii_case("referer") {
                        referer = Some(val_str.to_string());
                    } else if key.eq_ignore_ascii_case("user-agent") {
                        user_agent = Some(val_str.to_string());
                    }
                }
            }
            if let Some(c) = cookie {
                headers.insert("Cookie".to_string(), c);
            }

            let subtitles = extract_dot_path(entry, &fm.subtitles)
                .and_then(Value::as_array)
                .map(|sub_arr| {
                    sub_arr
                        .iter()
                        .filter_map(|s| {
                            let s_url = extract_string(s, &fm.subtitle_url)?;
                            if !s_url.starts_with("http://") && !s_url.starts_with("https://") {
                                return None;
                            }
                            let lang = extract_string(s, &fm.subtitle_lang)
                                .unwrap_or_else(|| "und".to_string());
                            Some(ProviderSubtitleTrack { url: s_url, lang })
                        })
                        .collect()
                })
                .unwrap_or_default();

            sources.push(ProviderStreamSource {
                url,
                quality,
                referer,
                user_agent,
                headers,
                subtitles,
            });
        }

        if sources.is_empty() {
            if filtered_placeholders > 0 && filtered_streams == 0 {
                let snippet = truncate_error_body(&json.to_string(), 300);
                return Err(format!(
                    "Provider '{}': All returned streams were placeholder/update notices.{req_info} Response snippet: {snippet}",
                    self.config.id
                ));
            }
            if filtered_streams > 0 {
                let snippet = truncate_error_body(&json.to_string(), 300);
                return Err(format!(
                    "Provider '{}': All returned streams ({filtered_streams} filtered by format/size rules, {filtered_placeholders} placeholders) were excluded.{req_info} Response snippet: {snippet}",
                    self.config.id
                ));
            }
            if let Some(first) = arr.first() {
                let first_snippet = truncate_error_body(&first.to_string(), 300);
                return Err(format!(
                    "Provider '{}' returned {} item(s) at '{}' but 0 playable streams (url field '{}').{req_info} First item: {}",
                    self.config.id, arr.len(), fm.streams, fm.stream_url, first_snippet
                ));
            }
            let snippet = truncate_error_body(&json.to_string(), 250);
            return Err(format!(
                "Provider '{}' returned 0 items at '{}' (url field '{}').{req_info} Response snippet: {}",
                self.config.id, fm.streams, fm.stream_url, snippet
            ));
        }

        Ok(sources)
    }
}

fn extract_dubs(root: &Value, details_obj: &Value) -> Vec<ProviderDubVariant> {
    let mut arr_opt: Option<&Vec<Value>> = None;
    for candidate in ["dubs", "data.dubs"] {
        if let Some(found) = extract_dot_path(details_obj, candidate)
            .or_else(|| extract_dot_path(root, candidate))
            .and_then(Value::as_array)
        {
            arr_opt = Some(found);
            break;
        }
    }
    let Some(arr) = arr_opt else {
        return Vec::new();
    };

    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(id) = extract_string(entry, "subject_id")
            .or_else(|| extract_string(entry, "subjectId"))
            .or_else(|| extract_string(entry, "id"))
            .filter(|s| s != "0")
        else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(label) = extract_string(entry, "lang_name")
            .or_else(|| extract_string(entry, "langName"))
            .or_else(|| extract_string(entry, "language"))
            .or_else(|| extract_string(entry, "label"))
            .or_else(|| extract_string(entry, "name"))
        else {
            continue;
        };
        out.push(ProviderDubVariant { id, label });
    }
    out
}

fn extract_language(entry: &Value) -> Option<String> {
    for key in ["language", "lang", "original_language"] {
        if let Some(val) = extract_string(entry, key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if let Some(corner) = extract_string(entry, "corner") {
        let trimmed = corner.trim();
        let lower = trimmed.to_ascii_lowercase();
        let is_non_lang_badge = matches!(
            lower.as_str(),
            "" | "cam" | "hd" | "new" | "vip" | "4k" | "ts" | "hot" | "free" | "sub" | "dub"
        );
        if !is_non_lang_badge {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn extract_genres(entry: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for key in ["genre", "genres"] {
        let Some(val) = entry.get(key) else {
            continue;
        };
        match val {
            Value::String(s) => {
                for part in s.split(',') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
                        out.push(trimmed.to_string());
                    }
                }
            }
            Value::Array(arr) => {
                for elem in arr {
                    if let Some(s) = elem.as_str() {
                        let trimmed = s.trim();
                        if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
                            out.push(trimmed.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

fn truncate_error_body(raw: &str, max_chars: usize) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        let mut out: String = collapsed.chars().take(max_chars).collect();
        out.push_str("...");
        out
    }
}

const DEFAULT_BODY_HASH_MAX_BYTES: usize = 102_400;

pub fn decode_signing_key(
    secret_key: &str,
    secret_key_encoding: Option<&str>,
) -> Result<Vec<u8>, String> {
    let enc = secret_key_encoding
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("utf8")
        .to_ascii_lowercase();
    match enc.as_str() {
        "utf8" => Ok(secret_key.as_bytes().to_vec()),
        "base64" => {
            let trimmed = secret_key.trim();
            base64::engine::general_purpose::STANDARD
                .decode(trimmed)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(trimmed))
                .map_err(|e| format!("Failed to decode base64 signing secret_key: {e}"))
        }
        other => Err(format!(
            "Unsupported secret_key_encoding '{other}' (expected 'utf8' or 'base64')."
        )),
    }
}

pub fn canonicalize_path_and_query(path: &str, query: &str) -> String {
    let trimmed_query = query.trim();
    if trimmed_query.is_empty() {
        return path.to_string();
    }
    let mut pairs: Vec<(&str, &str)> = trimmed_query
        .split('&')
        .filter(|seg| !seg.is_empty())
        .map(|seg| match seg.split_once('=') {
            Some((k, v)) => (k, v),
            None => (seg, ""),
        })
        .collect();
    if pairs.is_empty() {
        return path.to_string();
    }
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let sorted = pairs
        .into_iter()
        .map(|(k, v)| {
            if v.is_empty() && !trimmed_query.contains(&format!("{k}=")) {
                k.to_string()
            } else {
                format!("{k}={v}")
            }
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{path}?{sorted}")
}

#[allow(clippy::too_many_arguments)]
pub fn build_canonical_v2_payload(
    method: &str,
    accept: &str,
    content_type: &str,
    body: &str,
    timestamp_ms: &str,
    body_hash_max_bytes: usize,
    path: &str,
    query: &str,
) -> String {
    let body_bytes = body.as_bytes();
    let (body_len_str, body_md5_str) = if body_bytes.is_empty() {
        (String::new(), String::new())
    } else {
        let len_s = body_bytes.len().to_string();
        let slice_len = body_bytes.len().min(body_hash_max_bytes);
        let md5_hex = hex::encode(Md5::digest(&body_bytes[..slice_len]));
        (len_s, md5_hex)
    };
    let canonical_target = canonicalize_path_and_query(path, query);
    [
        method.to_ascii_uppercase(),
        accept.to_string(),
        content_type.to_string(),
        body_len_str,
        timestamp_ms.to_string(),
        body_md5_str,
        canonical_target,
    ]
    .join("\n")
}

pub fn compute_signature_with_key_bytes(
    algorithm: &str,
    encoding: &str,
    key_bytes: &[u8],
    payload: &str,
) -> Result<String, String> {
    let alg = algorithm.trim().to_ascii_lowercase();
    let enc = encoding.trim().to_ascii_lowercase();

    let digest_bytes: Vec<u8> = match alg.as_str() {
        "hmac-md5" => {
            let mut mac = HmacMd5::new_from_slice(key_bytes)
                .map_err(|e| format!("Invalid HMAC-MD5 key: {e}"))?;
            mac.update(payload.as_bytes());
            mac.finalize().into_bytes().to_vec()
        }
        "hmac-sha256" => {
            let mut mac = HmacSha256::new_from_slice(key_bytes)
                .map_err(|e| format!("Invalid HMAC-SHA256 key: {e}"))?;
            mac.update(payload.as_bytes());
            mac.finalize().into_bytes().to_vec()
        }
        other => {
            return Err(format!(
                "Unsupported HMAC signing algorithm '{other}' (expected 'hmac-md5' or 'hmac-sha256')."
            ));
        }
    };

    match enc.as_str() {
        "hex" => Ok(hex::encode(digest_bytes)),
        "base64" => Ok(base64::engine::general_purpose::STANDARD.encode(digest_bytes)),
        other => Err(format!(
            "Unsupported signature encoding '{other}' (expected 'hex' or 'base64')."
        )),
    }
}

#[cfg(test)]
pub fn compute_signature(
    algorithm: &str,
    encoding: &str,
    secret_key: &str,
    payload: &str,
) -> Result<String, String> {
    compute_signature_with_key_bytes(algorithm, encoding, secret_key.as_bytes(), payload)
}

#[allow(clippy::too_many_arguments)]
fn apply_signing_headers(
    headers: &mut HeaderMap,
    sig: &SigningConfig,
    method: &str,
    path: &str,
    query: &str,
    body: &str,
    timestamp: &str,
    timestamp_ms: &str,
) -> Result<(), String> {
    let key_bytes = decode_signing_key(&sig.secret_key, sig.secret_key_encoding.as_deref())?;
    let mode = sig
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("template")
        .to_ascii_lowercase();

    let payload = if mode == "canonical_v2" {
        let accept = headers
            .get(reqwest::header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let content_type = headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let max_bytes = sig.body_hash_max_bytes.unwrap_or(DEFAULT_BODY_HASH_MAX_BYTES);
        build_canonical_v2_payload(
            method,
            accept,
            content_type,
            body,
            timestamp_ms,
            max_bytes,
            path,
            query,
        )
    } else {
        ConfigurableJsonProvider::render_template(
            &sig.format,
            &[
                ("timestamp", timestamp),
                ("timestamp_ms", timestamp_ms),
                ("path", path),
                ("query", query),
                ("method", method),
                ("body", body),
            ],
            false,
        )
    };

    let signature =
        compute_signature_with_key_bytes(&sig.algorithm, &sig.encoding, &key_bytes, &payload)?;

    let header_tpl = sig
        .header_format
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("{signature}");
    let formatted_header = header_tpl
        .replace("{timestamp_ms}", timestamp_ms)
        .replace("{timestamp}", timestamp)
        .replace("{signature}", &signature);

    let sig_name = HeaderName::from_bytes(sig.header_name.trim().as_bytes())
        .map_err(|e| format!("Invalid signing header_name '{}': {e}", sig.header_name))?;
    let sig_val = HeaderValue::from_str(&formatted_header)
        .map_err(|e| format!("Invalid signature header value: {e}"))?;
    headers.insert(sig_name, sig_val);

    if let Some(ts_hdr) = sig.timestamp_header.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let ts_name = HeaderName::from_bytes(ts_hdr.as_bytes())
            .map_err(|e| format!("Invalid signing timestamp_header '{ts_hdr}': {e}"))?;
        let ts_val = HeaderValue::from_str(timestamp)
            .map_err(|e| format!("Invalid timestamp header value: {e}"))?;
        headers.insert(ts_name, ts_val);
    }

    Ok(())
}

pub fn extract_dot_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Some(root);
    }
    let mut current = root;
    for segment in trimmed.split('.') {
        let seg = segment.trim();
        if seg.is_empty() {
            continue;
        }
        match current {
            Value::Object(map) => {
                current = map.get(seg)?;
            }
            Value::Array(arr) => {
                let idx = seg.parse::<usize>().ok()?;
                current = arr.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(current)
}

fn extract_string(root: &Value, path: &str) -> Option<String> {
    let val = extract_dot_path(root, path)?;
    match val {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn extract_u32(root: &Value, path: &str) -> Option<u32> {
    let val = extract_dot_path(root, path)?;
    match val {
        Value::Number(n) => n.as_u64().and_then(|u| u32::try_from(u).ok()),
        Value::String(s) => s.trim().chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u32>().ok(),
        _ => None,
    }
}

fn extract_i32(root: &Value, path: &str) -> Option<i32> {
    let val = extract_dot_path(root, path)?;
    match val {
        Value::Number(n) => n.as_i64().and_then(|i| i32::try_from(i).ok()),
        Value::String(s) => s
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<i32>()
            .ok(),
        _ => None,
    }
}

fn extract_f64(root: &Value, path: &str) -> Option<f64> {
    let val = extract_dot_path(root, path)?;
    match val {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

pub fn normalize_media_type(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "1" => "movie".to_string(),
        "2" => "series".to_string(),
        "" => "movie".to_string(),
        other if other.contains("series") => "series".to_string(),
        other if other.contains("tv") || other.contains("show") => "tv".to_string(),
        other => other.to_string(),
    }
}

pub fn resolve_details_root<'a>(json: &'a Value, fm: &FieldMappings) -> &'a Value {
    if let Some(root) = fm
        .details_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return extract_dot_path(json, root).unwrap_or(json);
    }
    if extract_string(json, &fm.title).is_some() {
        return json;
    }
    for candidate in ["data.subject", "data"] {
        if let Some(node) = extract_dot_path(json, candidate) {
            if extract_string(node, &fm.title).is_some() {
                return node;
            }
        }
    }
    json
}

pub fn expand_seasons_to_episodes(
    json: &Value,
    details_obj: &Value,
    fm: &FieldMappings,
) -> Vec<ProviderEpisode> {
    let Some(seasons_path) = fm
        .seasons_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Vec::new();
    };

    let Some(seasons_arr) = extract_dot_path(json, seasons_path)
        .or_else(|| extract_dot_path(details_obj, seasons_path))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    let se_field = fm
        .season_number_field
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("se");
    let max_ep_field = fm
        .season_max_ep_field
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("maxEp");

    let mut episodes = Vec::new();
    for season_obj in seasons_arr {
        let se = extract_u32(season_obj, se_field).unwrap_or(1);
        let max_ep = extract_u32(season_obj, max_ep_field).unwrap_or(0).min(2000);
        for ep in 1..=max_ep {
            episodes.push(ProviderEpisode {
                id: format!("{se}:{ep}"),
                season: se,
                episode: ep,
                title: format!("Episode {ep}"),
            });
        }
    }
    episodes
}

pub fn parse_season_episode(episode_id: Option<&str>) -> (String, String) {
    let raw = episode_id.unwrap_or("").trim();
    if raw.is_empty() {
        return ("0".to_string(), "0".to_string());
    }
    if let Some((se, ep)) = raw.split_once(':') {
        let se = se.trim();
        let ep = ep.trim();
        return (
            if se.is_empty() { "0" } else { se }.to_string(),
            if ep.is_empty() { "0" } else { ep }.to_string(),
        );
    }
    ("1".to_string(), raw.to_string())
}

#[async_trait]
impl MediaProvider for ConfigurableJsonProvider {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn name(&self) -> &str {
        &self.config.name
    }

    fn kind(&self) -> &str {
        "json_rest"
    }

    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let (status_code, json) = self
            .fetch_json_with_status(&self.config.endpoints.search, &[("query", query.trim())])
            .await?;
        self.parse_search_response(status_code, &json)
    }

    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String> {
        let json = self
            .fetch_json_with_fallback(&self.config.endpoints.details, &[("id", media_id)])
            .await?;
        let fm = &self.config.field_mappings;
        let details_obj = resolve_details_root(&json, fm);

        let id = extract_string(details_obj, &fm.id).unwrap_or_else(|| media_id.to_string());
        let title = extract_string(details_obj, &fm.title)
            .ok_or_else(|| format!("Provider '{}' details response missing '{}'.", self.config.id, fm.title))?;
        let poster = extract_string(details_obj, &fm.poster).unwrap_or_default();
        let description = extract_string(details_obj, &fm.description).unwrap_or_default();
        let mut media_type = extract_string(details_obj, &fm.media_type)
            .map(|s| normalize_media_type(&s))
            .unwrap_or_else(|| "movie".to_string());

        let mut episodes = self.extract_episodes_from_json(&json, details_obj);

        if episodes.is_empty() {
            if let Some(seasons_ep) = self
                .config
                .endpoints
                .seasons
                .as_ref()
                .filter(|ep| !ep.path().trim().is_empty())
            {
                if let Ok(seasons_json) = self
                    .fetch_json_with_fallback(seasons_ep, &[("id", media_id)])
                    .await
                {
                    episodes = self.extract_episodes_from_json(&seasons_json, &seasons_json);
                }
            }
        }

        if !episodes.is_empty() && media_type == "movie" {
            media_type = "series".to_string();
        }

        let dubs = extract_dubs(&json, details_obj);

        Ok(ProviderMediaDetails {
            id,
            title,
            poster,
            description,
            media_type,
            episodes,
            dubs,
        })
    }

    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let ep_val = episode_id.unwrap_or("");
        let (season_s, episode_s) = parse_season_episode(episode_id);
        let vars = [
            ("id", media_id),
            ("episode_id", ep_val),
            ("season", season_s.as_str()),
            ("episode", episode_s.as_str()),
        ];
        let method = self.config.endpoints.streams.method();
        let rendered_path =
            Self::render_template(self.config.endpoints.streams.path().trim(), &vars, true);
        let req_ctx = format!("{method} {rendered_path}");

        let captions_ep = self
            .config
            .endpoints
            .captions
            .as_ref()
            .filter(|ep| !ep.path().trim().is_empty());

        let (streams_res, captions_res) = if let Some(cap_ep) = captions_ep {
            let (s, c) = tokio::join!(
                self.fetch_json_with_fallback(&self.config.endpoints.streams, &vars),
                self.fetch_json_with_fallback(cap_ep, &vars),
            );
            (s, Some(c))
        } else {
            (
                self.fetch_json_with_fallback(&self.config.endpoints.streams, &vars)
                    .await,
                None,
            )
        };

        let json = streams_res?;
        let mut sources = self.parse_streams_response(&json, Some(&req_ctx))?;

        if let Some(Ok(cap_json)) = captions_res {
            let external_subs = self.parse_captions_response(&cap_json);
            if !external_subs.is_empty() {
                for src in &mut sources {
                    let mut existing: std::collections::HashSet<String> =
                        src.subtitles.iter().map(|s| s.url.clone()).collect();
                    for sub in &external_subs {
                        if existing.insert(sub.url.clone()) {
                            src.subtitles.push(sub.clone());
                        }
                    }
                }
            }
        }

        Ok(sources)
    }

    fn supported_feeds(&self) -> (bool, bool, bool) {
        let eps = &self.config.endpoints;
        let has = |opt: &Option<EndpointSpec>| {
            opt.as_ref().is_some_and(|e| !e.path().trim().is_empty())
        };
        (has(&eps.home), has(&eps.movies), has(&eps.series))
    }

    async fn get_feed(&self, feed: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let eps = &self.config.endpoints;
        let selected = match feed.trim().to_ascii_lowercase().as_str() {
            "movies" => eps.movies.as_ref().or(eps.home.as_ref()),
            "series" => eps.series.as_ref().or(eps.home.as_ref()),
            _ => eps.home.as_ref(),
        };
        let Some(ep) = selected.filter(|e| !e.path().trim().is_empty()) else {
            return Err(format!(
                "Provider '{}' has no '{feed}' feed endpoint configured.",
                self.config.id
            ));
        };
        let (status_code, json) = self.fetch_json_with_status(ep, &[]).await?;
        self.parse_feed_response(status_code, &json)
    }
}

#[cfg(test)]
#[path = "configurable_tests.rs"]
mod tests;
