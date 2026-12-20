use crate::providers::config::{EndpointSpec, ProviderConfig, SigningConfig};
use crate::providers::{
    MediaProvider, ProviderEpisode, ProviderMediaDetails, ProviderMediaItem, ProviderStreamSource,
    ProviderSubtitleTrack,
};
use async_trait::async_trait;
use base64::Engine as _;
use chrono::Utc;
use hmac::{Hmac, Mac};
use md5::Md5;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use serde_json::Value;
use sha2::Sha256;
use std::sync::OnceLock;
use std::time::Duration;

type HmacMd5 = Hmac<Md5>;
type HmacSha256 = Hmac<Sha256>;

static PROVIDER_HTTP: OnceLock<Client> = OnceLock::new();

fn shared_http_client() -> Client {
    PROVIDER_HTTP
        .get_or_init(|| {
            Client::builder()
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
}

impl ConfigurableJsonProvider {
    pub fn new(config: ProviderConfig) -> Self {
        Self { config }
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

    fn build_base_headers(&self) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in &self.config.headers {
            if k.chars().any(char::is_control) || v.chars().any(char::is_control) {
                continue;
            }
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.trim().as_bytes()),
                HeaderValue::from_str(v.trim()),
            ) {
                map.insert(name, val);
            }
        }
        map
    }

    fn split_path_and_query(rel: &str) -> (&str, &str) {
        match rel.split_once('?') {
            Some((p, q)) => (p, q),
            None => (rel, ""),
        }
    }

    async fn fetch_json_with_fallback(
        &self,
        endpoint: &EndpointSpec,
        vars: &[(&str, &str)],
    ) -> Result<Value, String> {
        if self.config.hosts.is_empty() {
            return Err(format!(
                "Provider '{}' has no configured hosts in providers.json.",
                self.config.id
            ));
        }

        let raw_path = endpoint.path().trim();
        if raw_path.is_empty() {
            return Err(format!(
                "Provider '{}' has an empty endpoint path.",
                self.config.id
            ));
        }

        let method = endpoint.method();
        let rendered_path = Self::render_template(raw_path, vars, true);
        let (path_only, query_only) = Self::split_path_and_query(&rendered_path);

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
        let base_headers = self.build_base_headers();
        let mut errors: Vec<String> = Vec::new();

        for raw_host in &self.config.hosts {
            let host = raw_host.trim().trim_end_matches('/');
            if !host.starts_with("http://") && !host.starts_with("https://") {
                errors.push(format!("{host}: invalid URL scheme"));
                continue;
            }
            let full_url = if rendered_path.starts_with('/') {
                format!("{host}{rendered_path}")
            } else {
                format!("{host}/{rendered_path}")
            };

            let mut headers = base_headers.clone();
            if let Some(sig_cfg) = &self.config.signing {
                let ts = Utc::now().timestamp().to_string();
                apply_signing_headers(
                    &mut headers,
                    sig_cfg,
                    method,
                    path_only,
                    query_only,
                    body_str.as_deref().unwrap_or(""),
                    &ts,
                )?;
            }

            let mut req = if method.eq_ignore_ascii_case("POST") {
                if body_str.is_some() && !headers.contains_key(reqwest::header::CONTENT_TYPE) {
                    headers.insert(
                        reqwest::header::CONTENT_TYPE,
                        HeaderValue::from_static("application/json"),
                    );
                }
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
            if status.as_u16() == 403 || status.is_server_error() {
                let raw_body = resp.text().await.unwrap_or_default();
                let snippet = truncate_error_body(&raw_body, 200);
                if snippet.is_empty() {
                    errors.push(format!("{host}: HTTP {}", status.as_u16()));
                } else {
                    errors.push(format!("{host}: HTTP {} — {snippet}", status.as_u16()));
                }
                continue;
            }
            if !status.is_success() {
                let raw_body = resp.text().await.unwrap_or_default();
                let snippet = truncate_error_body(&raw_body, 200);
                return if snippet.is_empty() {
                    Err(format!(
                        "Provider '{}' returned HTTP {} from {host}.",
                        self.config.id,
                        status.as_u16()
                    ))
                } else {
                    Err(format!(
                        "Provider '{}' returned HTTP {} from {host}: {snippet}",
                        self.config.id,
                        status.as_u16()
                    ))
                };
            }

            return resp
                .json::<Value>()
                .await
                .map_err(|e| format!("Provider '{}' returned invalid JSON from {host}: {e}", self.config.id));
        }

        Err(format!(
            "All hosts failed for provider '{}': {}",
            self.config.id,
            errors.join(" | ")
        ))
    }

    fn default_header(&self, name: &str) -> Option<String> {
        self.config
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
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

pub fn compute_signature(
    algorithm: &str,
    encoding: &str,
    secret_key: &str,
    payload: &str,
) -> Result<String, String> {
    let alg = algorithm.trim().to_ascii_lowercase();
    let enc = encoding.trim().to_ascii_lowercase();

    let digest_bytes: Vec<u8> = match alg.as_str() {
        "hmac-md5" => {
            let mut mac = HmacMd5::new_from_slice(secret_key.as_bytes())
                .map_err(|e| format!("Invalid HMAC-MD5 key: {e}"))?;
            mac.update(payload.as_bytes());
            mac.finalize().into_bytes().to_vec()
        }
        "hmac-sha256" => {
            let mut mac = HmacSha256::new_from_slice(secret_key.as_bytes())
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

fn apply_signing_headers(
    headers: &mut HeaderMap,
    sig: &SigningConfig,
    method: &str,
    path: &str,
    query: &str,
    body: &str,
    timestamp: &str,
) -> Result<(), String> {
    let payload = ConfigurableJsonProvider::render_template(
        &sig.format,
        &[
            ("timestamp", timestamp),
            ("path", path),
            ("query", query),
            ("method", method),
            ("body", body),
        ],
        false,
    );

    let signature = compute_signature(&sig.algorithm, &sig.encoding, &sig.secret_key, &payload)?;

    let sig_name = HeaderName::from_bytes(sig.header_name.trim().as_bytes())
        .map_err(|e| format!("Invalid signing header_name '{}': {e}", sig.header_name))?;
    let sig_val = HeaderValue::from_str(&signature)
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
        let json = self
            .fetch_json_with_fallback(&self.config.endpoints.search, &[("query", query.trim())])
            .await?;
        let fm = &self.config.field_mappings;

        let arr = extract_dot_path(&json, &fm.search_items)
            .and_then(Value::as_array)
            .or_else(|| json.as_array())
            .ok_or_else(|| {
                format!(
                    "Provider '{}' search response missing array at '{}'.",
                    self.config.id, fm.search_items
                )
            })?;

        let mut items = Vec::with_capacity(arr.len());
        for entry in arr {
            let Some(id) = extract_string(entry, &fm.id) else {
                continue;
            };
            let Some(title) = extract_string(entry, &fm.title) else {
                continue;
            };
            let poster = extract_string(entry, &fm.poster).unwrap_or_default();
            let raw_type = extract_string(entry, &fm.media_type)
                .unwrap_or_else(|| "movie".to_string())
                .to_ascii_lowercase();
            let media_type = if raw_type.contains("tv") || raw_type.contains("series") || raw_type.contains("show") {
                "tv".to_string()
            } else {
                "movie".to_string()
            };
            let year = extract_i32(entry, &fm.year);

            items.push(ProviderMediaItem {
                id,
                title,
                poster,
                media_type,
                year,
            });
        }

        Ok(items)
    }

    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String> {
        let json = self
            .fetch_json_with_fallback(&self.config.endpoints.details, &[("id", media_id)])
            .await?;
        let fm = &self.config.field_mappings;

        let id = extract_string(&json, &fm.id).unwrap_or_else(|| media_id.to_string());
        let title = extract_string(&json, &fm.title)
            .ok_or_else(|| format!("Provider '{}' details response missing '{}'.", self.config.id, fm.title))?;
        let poster = extract_string(&json, &fm.poster).unwrap_or_default();
        let description = extract_string(&json, &fm.description).unwrap_or_default();
        let raw_type = extract_string(&json, &fm.media_type)
            .unwrap_or_else(|| "movie".to_string())
            .to_ascii_lowercase();

        let episodes: Vec<ProviderEpisode> = extract_dot_path(&json, &fm.episodes)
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

        let media_type = if !episodes.is_empty() || raw_type.contains("tv") || raw_type.contains("series") {
            "tv".to_string()
        } else {
            "movie".to_string()
        };

        Ok(ProviderMediaDetails {
            id,
            title,
            poster,
            description,
            media_type,
            episodes,
        })
    }

    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let ep_val = episode_id.unwrap_or("");
        let json = self
            .fetch_json_with_fallback(
                &self.config.endpoints.streams,
                &[("id", media_id), ("episode_id", ep_val)],
            )
            .await?;
        let fm = &self.config.field_mappings;

        let arr = extract_dot_path(&json, &fm.streams)
            .and_then(Value::as_array)
            .or_else(|| json.as_array())
            .ok_or_else(|| {
                format!(
                    "Provider '{}' streams response missing array at '{}'.",
                    self.config.id, fm.streams
                )
            })?;

        let default_referer = self.default_header("referer");
        let default_ua = self.default_header("user-agent");

        let mut sources = Vec::with_capacity(arr.len());
        for entry in arr {
            let Some(url) = extract_string(entry, &fm.stream_url) else {
                continue;
            };
            if !url.starts_with("http://") && !url.starts_with("https://") {
                continue;
            }
            let quality = extract_string(entry, &fm.quality).unwrap_or_else(|| "Auto".to_string());
            let referer = extract_string(entry, &fm.referer).or_else(|| default_referer.clone());
            let user_agent =
                extract_string(entry, &fm.user_agent).or_else(|| default_ua.clone());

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
                subtitles,
            });
        }

        Ok(sources)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::config::{default_providers_config, validate_providers_config, ProvidersConfigFile};

    #[test]
    fn computes_hmac_md5_hex_and_sha256_base64() {
        let md5_hex = compute_signature("hmac-md5", "hex", "secret", "GET:/api/search:1700").unwrap();
        assert_eq!(md5_hex.len(), 32);
        assert!(md5_hex.chars().all(|c| c.is_ascii_hexdigit()));

        let sha_b64 = compute_signature("hmac-sha256", "base64", "secret", "POST:/api/search:1700:{}").unwrap();
        assert!(!sha_b64.is_empty());
        assert!(base64::engine::general_purpose::STANDARD.decode(&sha_b64).is_ok());

        assert!(compute_signature("hmac-sha1", "hex", "secret", "x").is_err());
    }

    #[test]
    fn extracts_nested_dot_paths_safely() {
        let doc: Value = serde_json::json!({
            "data": {
                "items": [
                    { "id": 42, "meta": { "title": "Sample" } }
                ]
            }
        });
        assert_eq!(extract_string(&doc, "data.items.0.id").as_deref(), Some("42"));
        assert_eq!(
            extract_string(&doc, "data.items.0.meta.title").as_deref(),
            Some("Sample")
        );
        assert_eq!(extract_string(&doc, "data.missing.path"), None);
    }

    #[test]
    fn endpoint_spec_supports_get_shorthand_and_post_body_template() {
        let get_ep: EndpointSpec = serde_json::from_str(r#""/api/detail?id={id}""#).unwrap();
        assert_eq!(get_ep.path(), "/api/detail?id={id}");
        assert_eq!(get_ep.method(), "GET");
        assert_eq!(get_ep.body_template(), None);

        let post_ep: EndpointSpec = serde_json::from_str(
            r#"{"path":"/api/search","method":"POST","body_template":"{\"q\":\"{query}\"}"}"#,
        )
        .unwrap();
        assert_eq!(post_ep.path(), "/api/search");
        assert_eq!(post_ep.method(), "POST");
        assert_eq!(post_ep.body_template(), Some(r#"{"q":"{query}"}"#));
    }

    #[test]
    fn default_providers_config_validates_and_round_trips() {
        let cfg = default_providers_config();
        validate_providers_config(&cfg).unwrap();
        let raw = serde_json::to_string_pretty(&cfg).unwrap();
        let parsed: ProvidersConfigFile = serde_json::from_str(&raw).unwrap();
        validate_providers_config(&parsed).unwrap();
        assert_eq!(parsed.providers.len(), 2);
    }

    #[test]
    fn rejects_unwrapped_or_unknown_fields_in_providers_config() {
        let unwrapped = r#"{"id":"x","name":"X","kind":"json_rest","hosts":["https://example.com"]}"#;
        assert!(serde_json::from_str::<ProvidersConfigFile>(unwrapped).is_err());

        let unknown_key = r#"{"version":1,"providers":[],"extra":true}"#;
        assert!(serde_json::from_str::<ProvidersConfigFile>(unknown_key).is_err());

        let missing_providers = r#"{"version":1}"#;
        assert!(serde_json::from_str::<ProvidersConfigFile>(missing_providers).is_err());
    }

    #[test]
    fn truncates_http_error_body_cleanly() {
        assert_eq!(
            truncate_error_body("  bad\n\trequest  body ", 200),
            "bad request body"
        );
        let long = "a".repeat(250);
        let truncated = truncate_error_body(&long, 200);
        assert!(truncated.ends_with("..."));
        assert_eq!(truncated.chars().count(), 203);
    }
}
