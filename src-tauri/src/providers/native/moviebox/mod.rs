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
    append_host_query_param, generate_gslb_sign, generate_x_client_build_with_salt,
    generate_x_client_token, parse_captions_json, parse_details_json, parse_home_feed_json,
    parse_play_info_with_notices, parse_resource_detectors_json,
    parse_resource_items_with_referer, parse_search_json, placeholder_stream_count,
    sign_canonical_v2, url_has_sign_param, value_id_str, MovieBoxSession, ParsedStreamEntry,
    PLACEHOLDER_ONLY_MESSAGE,
};
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, SET_COOKIE, USER_AGENT,
};
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

const RETRY_STATUS_CODES: &[u16] = &[403, 406, 407, 429, 500, 502, 503, 504];

pub const MOVIEBOX_ENV_VARS: &[&str] = &[
    "WINSTREAM_MOVIEBOX_HOSTS",
    "WINSTREAM_MOVIEBOX_SECRET",
    "WINSTREAM_MOVIEBOX_SECRET_ENCODING",
    "WINSTREAM_MOVIEBOX_CERT_SHA256",
    "WINSTREAM_MOVIEBOX_BUILD_SALT",
    "WINSTREAM_MOVIEBOX_PACKAGE_NAME",
    "WINSTREAM_MOVIEBOX_DEVICE_ID",
    "WINSTREAM_MOVIEBOX_APP_ID",
    "WINSTREAM_MOVIEBOX_REGION",
    "WINSTREAM_MOVIEBOX_USER_AGENT",
    "WINSTREAM_MOVIEBOX_STREAM_USER_AGENT",
    "WINSTREAM_MOVIEBOX_REFERER",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovieBoxConfigInput {
    pub hosts: Vec<String>,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    pub secret_encoding: Option<String>,
    #[serde(default)]
    pub client_build_cert_sha256: Option<String>,
    #[serde(default)]
    pub client_build_salt: Option<String>,
    #[serde(default)]
    pub gslb_package_name: Option<String>,
    #[serde(default)]
    pub gslb_device_id: Option<String>,
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub stream_user_agent: Option<String>,
    #[serde(default)]
    pub stream_referer: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovieBoxPersistedSettings {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub secret_encoding: String,
    #[serde(default)]
    pub client_build_cert_sha256: String,
    #[serde(default)]
    pub client_build_salt: String,
    #[serde(default)]
    pub gslb_package_name: String,
    #[serde(default)]
    pub gslb_device_id: String,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub stream_user_agent: String,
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
    pub client_build_cert_sha256: String,
    pub client_build_salt: String,
    pub gslb_package_name: String,
    pub gslb_device_id: String,
    pub app_id: String,
    pub region: String,
    pub user_agent: String,
    pub stream_user_agent: String,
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
    pub client_build_cert_sha256: String,
    pub client_build_salt: String,
    pub gslb_package_name: String,
    pub gslb_device_id: String,
    pub app_id: String,
    pub region: String,
    pub user_agent: String,
    pub stream_user_agent: String,
    pub stream_referer: String,
    pub source: &'static str,
    pub secret_source: &'static str,
    pub config_error: Option<String>,
    pub allow_private_hosts: bool,
    pub probe_streams: bool,
}

pub fn validate_moviebox_header_field(
    label: &str,
    raw: &str,
    max_len: usize,
) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > max_len {
        return Err(format!(
            "{label} exceeds maximum length of {max_len} characters."
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(format!("{label} cannot contain control characters."));
    }
    Ok(trimmed.to_string())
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
        let env_cert = std::env::var("WINSTREAM_MOVIEBOX_CERT_SHA256")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_salt = std::env::var("WINSTREAM_MOVIEBOX_BUILD_SALT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_package = std::env::var("WINSTREAM_MOVIEBOX_PACKAGE_NAME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_device_id = std::env::var("WINSTREAM_MOVIEBOX_DEVICE_ID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_app_id = std::env::var("WINSTREAM_MOVIEBOX_APP_ID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_region = std::env::var("WINSTREAM_MOVIEBOX_REGION")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_ua = std::env::var("WINSTREAM_MOVIEBOX_USER_AGENT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_stream_ua = std::env::var("WINSTREAM_MOVIEBOX_STREAM_USER_AGENT")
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

        let mut resolve_field = |label: &str,
                                 ui_val: Option<&str>,
                                 env_val: Option<&str>,
                                 max_len: usize|
         -> String {
            let raw = ui_val
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(env_val)
                .unwrap_or("");
            match validate_moviebox_header_field(label, raw, max_len) {
                Ok(clean) => clean,
                Err(err) => {
                    if config_error.is_none() {
                        config_error = Some(err);
                    }
                    String::new()
                }
            }
        };

        let ui_cert = ui_settings.map(|s| s.client_build_cert_sha256.as_str());
        let ui_salt = ui_settings.map(|s| s.client_build_salt.as_str());
        let ui_package = ui_settings.map(|s| s.gslb_package_name.as_str());
        let ui_device_id = ui_settings.map(|s| s.gslb_device_id.as_str());
        let ui_app_id = ui_settings.map(|s| s.app_id.as_str());
        let ui_region = ui_settings.map(|s| s.region.as_str());
        let ui_ua = ui_settings.map(|s| s.user_agent.as_str());
        let ui_stream_ua = ui_settings.map(|s| s.stream_user_agent.as_str());

        let client_build_cert_sha256 = resolve_field(
            "Client-Build Certificate SHA-256",
            ui_cert,
            env_cert.as_deref(),
            256,
        );
        let client_build_salt = resolve_field(
            "Client-Build Salt",
            ui_salt,
            env_salt.as_deref(),
            256,
        );
        let gslb_package_name = resolve_field(
            "GSLB Package Name",
            ui_package,
            env_package.as_deref(),
            256,
        );
        let gslb_device_id = resolve_field(
            "GSLB Device ID",
            ui_device_id,
            env_device_id.as_deref(),
            256,
        );
        let app_id = resolve_field("App ID", ui_app_id, env_app_id.as_deref(), 128);
        let region = resolve_field("Region", ui_region, env_region.as_deref(), 64);
        let stream_user_agent = resolve_field(
            "Stream Playback User-Agent",
            ui_stream_ua,
            env_stream_ua.as_deref(),
            512,
        );

        let ua_raw = ui_ua
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(env_ua.as_deref())
            .unwrap_or(&default_ua);
        let user_agent = match validate_moviebox_header_field("User-Agent", ua_raw, 512) {
            Ok(clean) if !clean.is_empty() => clean,
            Ok(_) => default_ua,
            Err(err) => {
                if config_error.is_none() {
                    config_error = Some(err);
                }
                default_ua
            }
        };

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

        let has_ui_extra = ui_settings.is_some_and(|s| {
            [
                s.client_build_cert_sha256.as_str(),
                s.client_build_salt.as_str(),
                s.gslb_package_name.as_str(),
                s.gslb_device_id.as_str(),
                s.app_id.as_str(),
                s.region.as_str(),
                s.user_agent.as_str(),
                s.stream_user_agent.as_str(),
                s.stream_referer.as_str(),
            ]
            .iter()
            .any(|v| !v.trim().is_empty())
        });
        let has_env_extra = [
            env_cert.as_deref(),
            env_salt.as_deref(),
            env_package.as_deref(),
            env_device_id.as_deref(),
            env_app_id.as_deref(),
            env_region.as_deref(),
            env_stream_ua.as_deref(),
        ]
        .iter()
        .any(Option::is_some);

        let has_ui = ui_hosts_raw.is_some() || secret_source == "secretStore" || has_ui_extra;
        let has_env = !env_hosts_raw.is_empty() || secret_source == "env" || has_env_extra;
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
            client_build_cert_sha256,
            client_build_salt,
            gslb_package_name,
            gslb_device_id,
            app_id,
            region,
            user_agent,
            stream_user_agent,
            stream_referer,
            source,
            secret_source,
            config_error,
            allow_private_hosts: false,
            probe_streams: true,
        }
    }

    pub fn is_configured(&self) -> bool {
        self.config_error.is_none() && !self.hosts.is_empty() && self.signing_secret.is_some()
    }
}

fn effective_stream_user_agent(cfg: &MovieBoxConfig) -> &str {
    if !cfg.stream_user_agent.is_empty() {
        &cfg.stream_user_agent
    } else {
        "ExoPlayerLib/2.19.1"
    }
}

fn toggle_bff_prefix(path: &str) -> Option<String> {
    if let Some(stripped) = path.strip_prefix("/wefeed-mobile-bff") {
        if stripped.is_empty() || stripped.starts_with('?') {
            None
        } else {
            Some(stripped.to_string())
        }
    } else if path.starts_with('/') {
        Some(format!("/wefeed-mobile-bff{path}"))
    } else {
        None
    }
}

pub struct MovieBoxNativeProvider {
    client: Client,
    config: RwLock<MovieBoxConfig>,
    session: Arc<RwLock<Option<MovieBoxSession>>>,
    init_lock: Arc<tokio::sync::Mutex<()>>,
    active_host_idx: Arc<AtomicUsize>,
    default_device_id: String,
    default_gaid: String,
    last_sign_cookie: Arc<RwLock<Option<String>>>,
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
            default_device_id: uuid::Uuid::new_v4().simple().to_string(),
            default_gaid: uuid::Uuid::new_v4().to_string(),
            last_sign_cookie: Arc::new(RwLock::new(None)),
        }
    }

    pub fn update_config(&self, next: MovieBoxConfig) {
        if let Ok(mut guard) = self.config.write() {
            *guard = next;
        }
        if let Ok(mut sess) = self.session.write() {
            *sess = None;
        }
        if let Ok(mut sc) = self.last_sign_cookie.write() {
            *sc = None;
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
            client_build_cert_sha256: cfg.client_build_cert_sha256,
            client_build_salt: cfg.client_build_salt,
            gslb_package_name: cfg.gslb_package_name,
            gslb_device_id: cfg.gslb_device_id,
            app_id: cfg.app_id,
            region: cfg.region,
            user_agent: cfg.user_agent,
            stream_user_agent: cfg.stream_user_agent,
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
        let content_type = "application/json;charset=UTF-8";
        let m_version = if url.contains("/play-info") {
            "4.0.02"
        } else if url.contains("/get-ext-captions") {
            "11.7.0"
        } else {
            "4.0.03.0930.03"
        };
        let token_hdr = generate_x_client_token(ts);
        let build_tag = generate_x_client_build_with_salt(
            ts,
            &cfg.client_build_cert_sha256,
            &cfg.client_build_salt,
        );
        let effective_device_id = if !cfg.gslb_device_id.is_empty() {
            cfg.gslb_device_id.as_str()
        } else {
            self.default_device_id.as_str()
        };
        let mut client_info_map = serde_json::Map::new();
        client_info_map.insert("version_name".to_string(), json!("4.0.03.0930.03"));
        client_info_map.insert("version_code".to_string(), json!(50020132));
        client_info_map.insert("os".to_string(), json!("android"));
        client_info_map.insert("os_version".to_string(), json!("13"));
        client_info_map.insert("lang".to_string(), json!("en"));
        client_info_map.insert("system_language".to_string(), json!("en"));
        client_info_map.insert("install_ch".to_string(), json!("ps"));
        client_info_map.insert("install_store".to_string(), json!("ps"));
        client_info_map.insert("net".to_string(), json!("NETWORK_WIFI"));
        client_info_map.insert("brand".to_string(), json!("Android"));
        client_info_map.insert("model".to_string(), json!("Pixel 6"));
        client_info_map.insert(
            "region".to_string(),
            json!(if !cfg.region.is_empty() {
                cfg.region.as_str()
            } else {
                "US"
            }),
        );
        client_info_map.insert("sp_code".to_string(), json!("40401"));
        client_info_map.insert("timezone".to_string(), json!("UTC"));
        client_info_map.insert("X-Play-Mode".to_string(), json!("2"));
        client_info_map.insert("X-Client-Build".to_string(), json!(build_tag));
        client_info_map.insert("gaid".to_string(), json!(self.default_gaid));
        client_info_map.insert("device_id".to_string(), json!(effective_device_id));
        let gslb_sign = if !cfg.gslb_package_name.is_empty() {
            client_info_map.insert("package_name".to_string(), json!(cfg.gslb_package_name));
            Some(generate_gslb_sign(
                &cfg.gslb_package_name,
                effective_device_id,
            ))
        } else {
            None
        };
        let client_info = Value::Object(client_info_map).to_string();
        let base_referer = url::Url::parse(url).ok().and_then(|u| {
            let host = u.host_str()?;
            let origin = if let Some(port) = u.port() {
                format!("{}://{host}:{port}/", u.scheme())
            } else {
                format!("{}://{host}/", u.scheme())
            };
            Some(origin)
        });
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
        headers.insert(
            HeaderName::from_static("x-sign-version"),
            HeaderValue::from_static("2.0"),
        );
        if let Ok(v) = HeaderValue::from_str(&ts.to_string()) {
            headers.insert(HeaderName::from_static("x-timestamp"), v);
        }
        if let Ok(v) = HeaderValue::from_str(&token_hdr) {
            headers.insert(HeaderName::from_static("x-client-token"), v);
        }
        if let Ok(v) = HeaderValue::from_str(&build_tag) {
            headers.insert(HeaderName::from_static("x-client-build"), v);
        }
        if let Ok(v) = HeaderValue::from_str(&client_info) {
            headers.insert(HeaderName::from_static("x-client-info"), v);
        }
        if let Some(ref gs) = gslb_sign {
            if let Ok(v) = HeaderValue::from_str(gs) {
                headers.insert(HeaderName::from_static("x-gslb-sign"), v);
            }
        }
        if !cfg.app_id.is_empty() {
            if let Ok(v) = HeaderValue::from_str(&cfg.app_id) {
                headers.insert(HeaderName::from_static("appid"), v);
            }
        }
        if !cfg.region.is_empty() {
            if let Ok(v) = HeaderValue::from_str(&cfg.region) {
                headers.insert(HeaderName::from_static("region"), v);
            }
        }
        headers.insert(
            HeaderName::from_static("x-client-status"),
            HeaderValue::from_static(if auth_token.is_some() { "0" } else { "1" }),
        );
        headers.insert(
            HeaderName::from_static("x-play-mode"),
            HeaderValue::from_static("2"),
        );
        headers.insert(
            HeaderName::from_static("x-m-version"),
            HeaderValue::from_static(m_version),
        );
        headers.insert(HeaderName::from_static("lang"), HeaderValue::from_static("en"));
        headers.insert(
            HeaderName::from_static("os"),
            HeaderValue::from_static("android"),
        );
        if let Some(ref base_ref) = base_referer {
            if let Ok(v) = HeaderValue::from_str(base_ref) {
                headers.insert(reqwest::header::REFERER, v);
            }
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

    fn absorb_sign_cookie(&self, headers: &HeaderMap) {
        for raw in headers.get_all(SET_COOKIE).iter() {
            let Ok(text) = raw.to_str() else {
                continue;
            };
            for part in text.split(';') {
                if let Some(val) = part.trim().strip_prefix("signCookie=") {
                    let clean = val.trim();
                    if !clean.is_empty() {
                        if let Ok(mut guard) = self.last_sign_cookie.write() {
                            *guard = Some(clean.to_string());
                        }
                        return;
                    }
                }
            }
        }
    }

    fn cached_sign_cookie(&self) -> Option<String> {
        self.last_sign_cookie
            .read()
            .ok()
            .and_then(|g| g.clone())
    }

    fn cached_valid_token(&self) -> Option<String> {
        self.session
            .read()
            .ok()
            .and_then(|g| g.as_ref().filter(|s| s.is_valid()).map(|s| s.token.clone()))
    }

    async fn ensure_session(
        &self,
        cfg: &MovieBoxConfig,
        secret: &[u8],
    ) -> Result<Option<String>, String> {
        if let Some(tok) = self.cached_valid_token() {
            return Ok(Some(tok));
        }
        let _lock = self.init_lock.lock().await;
        if let Some(tok) = self.cached_valid_token() {
            return Ok(Some(tok));
        }

        let login_res = self
            .request_hosts(
                cfg,
                secret,
                "POST",
                "/wefeed-mobile-bff/user-api/visitor-login",
                Some("{}"),
                None,
            )
            .await;
        let login_err = match login_res {
            Ok(val) => {
                if let Some(token) = val
                    .get("token")
                    .and_then(Value::as_str)
                    .filter(|t| !t.trim().is_empty())
                {
                    let uid = val
                        .get("uid")
                        .or_else(|| val.get("userId"))
                        .and_then(parser::value_id_str);
                    let sess = MovieBoxSession::from_token(token.to_string(), uid);
                    let tok = sess.token.clone();
                    if let Ok(mut guard) = self.session.write() {
                        *guard = Some(sess);
                    }
                    return Ok(Some(tok));
                }
                if let Some(tok) = self.cached_valid_token() {
                    return Ok(Some(tok));
                }
                None
            }
            Err(err) => {
                if let Some(tok) = self.cached_valid_token() {
                    return Ok(Some(tok));
                }
                if is_hard_security_or_transport_error(&err) {
                    return Err(err);
                }
                Some(err)
            }
        };

        // Fallback: bootstrap anonymous guest session via x-user header on /home.
        let home_res = self
            .request_hosts(cfg, secret, "GET", "/wefeed-mobile-bff/home", None, None)
            .await;
        if let Some(tok) = self.cached_valid_token() {
            return Ok(Some(tok));
        }
        if let (Some(l_err), Err(h_err)) = (login_err, home_res) {
            if is_hard_security_or_transport_error(&l_err)
                || is_hard_security_or_transport_error(&h_err)
            {
                return Err(l_err);
            }
        }
        Ok(None)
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
            .request_hosts(&cfg, &secret, method, path, body, token.as_deref())
            .await
        {
            Err(err) if err.contains("HTTP 401") || err.contains("HTTP 403") => {
                if let Ok(mut guard) = self.session.write() {
                    if let Some(ref old_tok) = token {
                        if guard.as_ref().is_some_and(|s| s.token == *old_tok) {
                            *guard = None;
                        }
                    } else {
                        *guard = None;
                    }
                }
                let refreshed = self.ensure_session(&cfg, &secret).await?;
                self.request_hosts(&cfg, &secret, method, path, body, refreshed.as_deref())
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
            let raw_url = format!("{}{path}", cfg.hosts[idx]);
            let url = append_host_query_param(&raw_url);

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

            let mut resp = match req.send().await {
                Ok(r) => r,
                Err(err) => {
                    diagnostics::log_warn("moviebox", format!("host {idx} failed: {err}"));
                    self.active_host_idx
                        .store((idx + 1) % total, Ordering::Relaxed);
                    last_err = format!("MovieBox request failed: {err}");
                    continue;
                }
            };

            self.absorb_x_user(resp.headers());
            self.absorb_sign_cookie(resp.headers());

            // Smart path healing on HTTP 404: toggle `/wefeed-mobile-bff` prefix,
            // re-sign, and retry once on the same host.
            if resp.status().as_u16() == 404 {
                if let Some(alt_path) = toggle_bff_prefix(path) {
                    let alt_url = append_host_query_param(&format!("{}{alt_path}", cfg.hosts[idx]));
                    if is_public_https_or_http_url(&alt_url, false, cfg.allow_private_hosts) {
                        if let Ok(alt_headers) =
                            self.build_headers(cfg, secret, method, &alt_url, body, auth_token)
                        {
                            let mut alt_req = match method {
                                "POST" => self.client.post(&alt_url),
                                _ => self.client.get(&alt_url),
                            }
                            .headers(alt_headers);
                            if let Some(b) = body {
                                alt_req = alt_req.body(b.to_string());
                            }
                            if let Ok(alt_resp) = alt_req.send().await {
                                self.absorb_x_user(alt_resp.headers());
                                self.absorb_sign_cookie(alt_resp.headers());
                                resp = alt_resp;
                            }
                        }
                    }
                }
            }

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
            match parse_api_response(resp).await {
                Ok(val) => {
                    self.active_host_idx.store(idx, Ordering::Relaxed);
                    return Ok(val);
                }
                Err(err) => {
                    last_err = err;
                    if i + 1 < total {
                        self.active_host_idx
                            .store((idx + 1) % total, Ordering::Relaxed);
                        continue;
                    }
                    return Err(last_err);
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

fn is_hard_security_or_transport_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("redirect")
        || lower.contains("blocked")
        || lower.contains("http 5")
        || lower.contains("request failed")
}

async fn parse_api_response(resp: Response) -> Result<Value, String> {
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("MovieBox returned HTTP {}", status.as_u16()));
    }
    let text = read_capped_text(resp, 16 * 1024 * 1024).await?;
    if text.trim().eq_ignore_ascii_case("ok") {
        return Ok(json!({}));
    }
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid MovieBox JSON response: {e}"))?;
    if let Some(code_num) = val
        .get("code")
        .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok())))
    {
        if code_num != 0 && code_num != 200 {
            let msg = val
                .get("msg")
                .or_else(|| val.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("API request rejected");
            return Err(format!("MovieBox API error (code {code_num}): {msg}"));
        }
    }
    let root_sign_cookie = val
        .get("signCookie")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToString::to_string);
    if let Some(mut data) = val.get("data").cloned() {
        if let (Some(sc), Some(obj)) = (root_sign_cookie, data.as_object_mut()) {
            let missing_or_empty = obj
                .get("signCookie")
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim().is_empty());
            if missing_or_empty {
                obj.insert("signCookie".to_string(), Value::String(sc));
            }
        }
        return Ok(data);
    }
    Ok(val)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeOutcome {
    Playable,
    Unreachable,
    Rejected(u16),
}

impl ProbeOutcome {
    fn rank(self) -> u8 {
        match self {
            ProbeOutcome::Playable => 2,
            ProbeOutcome::Unreachable => 1,
            ProbeOutcome::Rejected(_) => 0,
        }
    }
}

async fn probe_single_request(
    client: &Client,
    start_url: &str,
    user_agent: Option<&str>,
    referer: Option<&str>,
    cookie: Option<&str>,
    allow_private: bool,
) -> ProbeOutcome {
    let mut current = start_url.to_string();
    for hop in 0..4 {
        if !is_public_https_or_http_url(&current, false, allow_private) {
            return ProbeOutcome::Unreachable;
        }
        if !allow_private && verify_public_dns_host(&current).await.is_err() {
            return ProbeOutcome::Unreachable;
        }

        let mut head = client.head(&current);
        if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
            head = head.header(USER_AGENT, ua);
        }
        if let Some(ref_val) = referer.filter(|s| !s.trim().is_empty()) {
            head = head.header(reqwest::header::REFERER, ref_val);
        }
        if let Some(ck) = cookie.filter(|s| !s.trim().is_empty()) {
            head = head.header(reqwest::header::COOKIE, ck);
        }

        let mut resp = match head.send().await {
            Ok(r) => r,
            Err(_) => return ProbeOutcome::Unreachable,
        };

        let mut code = resp.status().as_u16();
        if matches!(code, 405 | 501) {
            let mut get = client.get(&current).header(reqwest::header::RANGE, "bytes=0-0");
            if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
                get = get.header(USER_AGENT, ua);
            }
            if let Some(ref_val) = referer.filter(|s| !s.trim().is_empty()) {
                get = get.header(reqwest::header::REFERER, ref_val);
            }
            if let Some(ck) = cookie.filter(|s| !s.trim().is_empty()) {
                get = get.header(reqwest::header::COOKIE, ck);
            }
            resp = match get.send().await {
                Ok(r) => r,
                Err(_) => return ProbeOutcome::Unreachable,
            };
            code = resp.status().as_u16();
        }

        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            if hop == 3 {
                return ProbeOutcome::Unreachable;
            }
            let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return ProbeOutcome::Unreachable;
            };
            let Ok(base) = url::Url::parse(&current) else {
                return ProbeOutcome::Unreachable;
            };
            let Ok(next) = base.join(loc) else {
                return ProbeOutcome::Unreachable;
            };
            current = next.to_string();
            continue;
        }

        return match code {
            200 | 206 => ProbeOutcome::Playable,
            401 | 403 | 404 | 410 | 428 | 429 | 451 => ProbeOutcome::Rejected(code),
            _ => ProbeOutcome::Unreachable,
        };
    }
    ProbeOutcome::Unreachable
}

async fn probe_and_heal_entry(
    client: Client,
    mut entry: ParsedStreamEntry,
    allow_private: bool,
    auth_token: Option<String>,
) -> (ParsedStreamEntry, ProbeOutcome) {
    let url = entry.source.url.clone();
    let ua = entry.source.user_agent.clone();
    let orig_referer = entry.source.referer.clone();
    let orig_cookie = entry
        .source
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| v.clone());

    let mut outcome = probe_single_request(
        &client,
        &url,
        ua.as_deref(),
        orig_referer.as_deref(),
        orig_cookie.as_deref(),
        allow_private,
    )
    .await;

    if matches!(outcome, ProbeOutcome::Rejected(401 | 403 | 429)) {
        if orig_referer.is_some() {
            let retry = probe_single_request(
                &client,
                &url,
                ua.as_deref(),
                None,
                orig_cookie.as_deref(),
                allow_private,
            )
            .await;
            if retry == ProbeOutcome::Playable {
                entry.source.referer = None;
                return (entry, ProbeOutcome::Playable);
            }
            outcome = retry;
        }

        if orig_cookie.is_some() {
            let retry = probe_single_request(
                &client,
                &url,
                ua.as_deref(),
                orig_referer.as_deref(),
                None,
                allow_private,
            )
            .await;
            if retry == ProbeOutcome::Playable {
                entry.source.headers.retain(|k, _| !k.eq_ignore_ascii_case("cookie"));
                return (entry, ProbeOutcome::Playable);
            }
            outcome = retry;
        }

        if orig_referer.is_some() && orig_cookie.is_some() {
            let retry =
                probe_single_request(&client, &url, ua.as_deref(), None, None, allow_private).await;
            if retry == ProbeOutcome::Playable {
                entry.source.referer = None;
                entry.source.headers.retain(|k, _| !k.eq_ignore_ascii_case("cookie"));
                return (entry, ProbeOutcome::Playable);
            }
            outcome = retry;
        }

        if orig_cookie.is_none() && !url_has_sign_param(&url) {
            if let Some(tok) = auth_token.as_deref().filter(|t| !t.trim().is_empty()) {
                let candidate_cookie = format!("signCookie={tok}");
                let retry = probe_single_request(
                    &client,
                    &url,
                    ua.as_deref(),
                    orig_referer.as_deref(),
                    Some(&candidate_cookie),
                    allow_private,
                )
                .await;
                if retry == ProbeOutcome::Playable {
                    entry
                        .source
                        .headers
                        .insert("Cookie".to_string(), candidate_cookie);
                    return (entry, ProbeOutcome::Playable);
                }
                if orig_referer.is_some() {
                    let retry_no_ref = probe_single_request(
                        &client,
                        &url,
                        ua.as_deref(),
                        None,
                        Some(&candidate_cookie),
                        allow_private,
                    )
                    .await;
                    if retry_no_ref == ProbeOutcome::Playable {
                        entry.source.referer = None;
                        entry
                            .source
                            .headers
                            .insert("Cookie".to_string(), candidate_cookie);
                        return (entry, ProbeOutcome::Playable);
                    }
                }
            }
        }
    }

    (entry, outcome)
}

async fn probe_stream_entries(
    entries: Vec<ParsedStreamEntry>,
    allow_private: bool,
    auth_token: Option<&str>,
) -> Vec<(ParsedStreamEntry, ProbeOutcome)> {
    let client = build_no_redirect_http_client(4, 3, None, allow_private);
    let mut results = Vec::with_capacity(entries.len());
    let mut join_set = tokio::task::JoinSet::new();
    let mut iter = entries.into_iter().enumerate();
    let mut in_flight = 0usize;

    loop {
        while in_flight < 10 {
            if let Some((idx, entry)) = iter.next() {
                let c = client.clone();
                let tok = auth_token.map(ToString::to_string);
                join_set.spawn(async move {
                    let (healed, outcome) = probe_and_heal_entry(c, entry, allow_private, tok).await;
                    (idx, healed, outcome)
                });
                in_flight += 1;
            } else {
                break;
            }
        }
        if in_flight == 0 {
            break;
        }
        if let Some(Ok((idx, healed, outcome))) = join_set.join_next().await {
            results.push((idx, healed, outcome));
        }
        in_flight -= 1;
    }

    results.sort_by_key(|(idx, _, _)| *idx);
    results.into_iter().map(|(_, e, o)| (e, o)).collect()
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

    fn supported_feeds(&self) -> (bool, bool, bool) {
        (true, true, true)
    }

    async fn get_feed(&self, feed: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let mut had_ok = false;
        let mut last_err: Option<String> = None;
        let mut record_res = |res: Result<Value, String>| -> Vec<ProviderMediaItem> {
            match res {
                Ok(val) => {
                    had_ok = true;
                    parse_home_feed_json(&val)
                }
                Err(err) => {
                    last_err = Some(err);
                    Vec::new()
                }
            }
        };

        let items = match feed.trim().to_ascii_lowercase().as_str() {
            "movies" => {
                let mut found = record_res(
                    self.get_json("/wefeed-mobile-bff/tab-operating?tabId=2&page=1&pageSize=24")
                        .await,
                );
                if found.is_empty() {
                    found = record_res(
                        self.post_json(
                            "/wefeed-mobile-bff/subject-api/daily-movie-rec",
                            &json!({ "page": 1, "pageSize": 24 }),
                        )
                        .await,
                    );
                }
                if found.is_empty() {
                    found = record_res(
                        self.post_json(
                            "/wefeed-mobile-bff/subject-api/genre-top",
                            &json!({ "type": "movie", "page": 1, "perPage": 24 }),
                        )
                        .await,
                    );
                }
                if !found.is_empty() {
                    let only_movies: Vec<ProviderMediaItem> = found
                        .iter()
                        .filter(|item| item.media_type.eq_ignore_ascii_case("movie"))
                        .cloned()
                        .collect();
                    if !only_movies.is_empty() {
                        only_movies
                    } else {
                        found
                    }
                } else {
                    record_res(self.get_json("/wefeed-mobile-bff/home").await)
                        .into_iter()
                        .filter(|item| item.media_type.eq_ignore_ascii_case("movie"))
                        .collect()
                }
            }
            "series" => {
                let mut found = record_res(
                    self.get_json("/wefeed-mobile-bff/tab-operating?tabId=5&page=1&pageSize=24")
                        .await,
                );
                if found.is_empty() {
                    found = record_res(
                        self.get_json("/wefeed-mobile-bff/tab-operating?tabId=19&page=1&pageSize=24")
                            .await,
                    );
                }
                if found.is_empty() {
                    found = record_res(
                        self.post_json(
                            "/wefeed-mobile-bff/subject-api/genre-top",
                            &json!({ "type": "tv", "page": 1, "perPage": 24 }),
                        )
                        .await,
                    );
                }
                if !found.is_empty() {
                    let only_tv: Vec<ProviderMediaItem> = found
                        .iter()
                        .filter(|item| item.media_type.eq_ignore_ascii_case("tv"))
                        .cloned()
                        .collect();
                    if !only_tv.is_empty() {
                        only_tv
                    } else {
                        found
                            .into_iter()
                            .map(|mut item| {
                                item.media_type = "tv".to_string();
                                item
                            })
                            .collect()
                    }
                } else {
                    record_res(self.get_json("/wefeed-mobile-bff/home").await)
                        .into_iter()
                        .filter(|item| item.media_type.eq_ignore_ascii_case("tv"))
                        .collect()
                }
            }
            _ => {
                let mut found = record_res(
                    self.get_json("/wefeed-mobile-bff/tab-operating?tabId=1&page=1&pageSize=24")
                        .await,
                );
                if found.is_empty() {
                    found = record_res(self.get_json("/wefeed-mobile-bff/home").await);
                }
                if found.is_empty() {
                    found = record_res(
                        self.post_json(
                            "/wefeed-mobile-bff/subject-api/daily-movie-rec",
                            &json!({ "page": 1, "pageSize": 24 }),
                        )
                        .await,
                    );
                }
                if found.is_empty() {
                    found = record_res(
                        self.post_json(
                            "/wefeed-mobile-bff/subject-api/genre-top",
                            &json!({ "type": "trending", "page": 1, "perPage": 24 }),
                        )
                        .await,
                    );
                }
                found
            }
        };

        if items.is_empty() && !had_ok {
            return Err(last_err.unwrap_or_else(|| "Failed to load MovieBox feed.".to_string()));
        }
        Ok(items)
    }

    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let body = json!({
            "keyword": trimmed,
            "page": 1,
            "perPage": 20,
            "pageSize": 20,
            "subjectType": 0,
            "type": 0,
            "q": trimmed
        });
        match self
            .post_json("/wefeed-mobile-bff/subject-api/search/v2", &body)
            .await
        {
            Ok(val) => {
                let parsed = parse_search_json(&val);
                if !parsed.is_empty() {
                    return Ok(parsed);
                }
            }
            Err(err) => {
                let lower = err.to_ascii_lowercase();
                if lower.contains("redirect") || lower.contains("blocked") {
                    return Err(err);
                }
            }
        }
        let v1_val = self
            .post_json("/wefeed-mobile-bff/subject-api/search", &body)
            .await?;
        Ok(parse_search_json(&v1_val))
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
        let initial_is_movie = season == 0 && episode == 0;
        let enc = encode_query_value(media_id);
        let play_path = if initial_is_movie {
            format!("/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={enc}")
        } else {
            format!(
                "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={enc}&se={season}&ep={episode}"
            )
        };
        let resource_path = if initial_is_movie {
            format!(
                "/wefeed-mobile-bff/subject-api/resource/v2?subjectId={enc}&page=1&perPage=20&all=0&startPosition=1&endPosition=1&pagerMode=2&resolution=0&isVip=true"
            )
        } else {
            format!(
                "/wefeed-mobile-bff/subject-api/resource/v2?subjectId={enc}&page=1&perPage=20&all=0&startPosition=1&endPosition=1&pagerMode=2&resolution=0&se={season}&epFrom={episode}&epTo={episode}&isVip=true"
            )
        };

        let detail_path = format!("/wefeed-mobile-bff/subject-api/get?subjectId={enc}");
        let (play_res, res_res, detail_res) = tokio::join!(
            self.get_json(&play_path),
            self.get_json(&resource_path),
            self.get_json(&detail_path)
        );

        let detail_is_movie = detail_res.as_ref().ok().is_some_and(|payload| {
            let data = payload.get("data").unwrap_or(payload);
            let subject = data.get("subject").unwrap_or(data);
            subject
                .get("subjectType")
                .or_else(|| subject.get("stype"))
                .or_else(|| subject.get("type"))
                .or_else(|| data.get("subjectType"))
                .or_else(|| data.get("stype"))
                .or_else(|| data.get("type"))
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
                == Some(1)
        });
        let is_movie = initial_is_movie || detail_is_movie;
        let (target_season, target_episode) = if is_movie { (0, 0) } else { (season, episode) };

        let stream_ua = effective_stream_user_agent(&cfg);
        let auth_token = self.cached_valid_token();
        let fallback_cookie = self.cached_sign_cookie();
        let fallback_cookie_ref = fallback_cookie.as_deref();

        let mut entries: Vec<ParsedStreamEntry> = Vec::new();
        let mut seen = HashSet::new();
        let mut recoverable_notices: Vec<(String, String)> = Vec::new();
        let mut seen_notices: HashSet<(String, String)> = HashSet::new();
        let mut push_notice = |rid: String, fail_url: String| {
            let key = (rid.clone(), fail_url.clone());
            if seen_notices.insert(key) {
                recoverable_notices.push((rid, fail_url));
            }
        };
        let mut placeholders = 0usize;
        let mut play_err = None;
        let mut play_had_any = false;
        let mut legacy_play_attempted = false;

        match play_res {
            Ok(payload) => {
                placeholders += placeholder_stream_count(&payload);
                let (found, notices) = parse_play_info_with_notices(
                    &payload,
                    &cfg.stream_referer,
                    Some(stream_ua),
                    fallback_cookie_ref,
                    cfg.allow_private_hosts,
                );
                if !found.is_empty() || !notices.is_empty() {
                    play_had_any = true;
                }
                for entry in found {
                    push_unique_entry(&mut entries, &mut seen, entry);
                }
                for (rid, fail_url) in notices {
                    push_notice(rid, fail_url);
                }
            }
            Err(err) => {
                play_err = Some(err);
            }
        }

        if !play_had_any && detail_is_movie && !initial_is_movie {
            let movie_play_path =
                format!("/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={enc}");
            if let Ok(payload) = self.get_json(&movie_play_path).await {
                placeholders += placeholder_stream_count(&payload);
                let (found, notices) = parse_play_info_with_notices(
                    &payload,
                    &cfg.stream_referer,
                    Some(stream_ua),
                    fallback_cookie_ref,
                    cfg.allow_private_hosts,
                );
                if !found.is_empty() || !notices.is_empty() {
                    play_had_any = true;
                }
                for entry in found {
                    push_unique_entry(&mut entries, &mut seen, entry);
                }
                for (rid, fail_url) in notices {
                    push_notice(rid, fail_url);
                }
            }
        }

        if !play_had_any {
            legacy_play_attempted = true;
            let legacy_path = if is_movie {
                format!("/wefeed-mobile-bff/subject-api/play-info?subjectId={enc}")
            } else {
                format!(
                    "/wefeed-mobile-bff/subject-api/play-info?subjectId={enc}&se={target_season}&ep={target_episode}"
                )
            };
            if let Ok(legacy_payload) = self.get_json(&legacy_path).await {
                placeholders += placeholder_stream_count(&legacy_payload);
                let (found, notices) = parse_play_info_with_notices(
                    &legacy_payload,
                    &cfg.stream_referer,
                    Some(stream_ua),
                    fallback_cookie_ref,
                    cfg.allow_private_hosts,
                );
                for entry in found {
                    push_unique_entry(&mut entries, &mut seen, entry);
                }
                for (rid, fail_url) in notices {
                    push_notice(rid, fail_url);
                }
            }
        }

        let mut res_had_any = false;
        if let Ok(res_payload) = res_res {
            let (found, notices) = parse_resource_items_with_referer(
                &res_payload,
                target_season,
                target_episode,
                &cfg.stream_referer,
                Some(stream_ua),
                fallback_cookie_ref,
                cfg.allow_private_hosts,
            );
            if !found.is_empty() || !notices.is_empty() {
                res_had_any = true;
            }
            for entry in found {
                push_unique_entry(&mut entries, &mut seen, entry);
            }
            for (rid, fail_url) in notices {
                push_notice(rid, fail_url);
            }
        }

        if is_movie && !res_had_any {
            if let Ok(retry_payload) = self
                .get_json(&format!(
                    "/wefeed-mobile-bff/subject-api/resource/v2?subjectId={enc}&page=1&perPage=20&all=0&startPosition=1&endPosition=1&pagerMode=2&resolution=0&se=0&epFrom=0&epTo=0&isVip=true"
                ))
                .await
            {
                let (found, notices) = parse_resource_items_with_referer(
                    &retry_payload,
                    target_season,
                    target_episode,
                    &cfg.stream_referer,
                    Some(stream_ua),
                    fallback_cookie_ref,
                    cfg.allow_private_hosts,
                );
                for entry in found {
                    push_unique_entry(&mut entries, &mut seen, entry);
                }
                for (rid, fail_url) in notices {
                    push_notice(rid, fail_url);
                }
            }
        }

        let first_notice_rid = recoverable_notices.first().map(|(rid, _)| rid.clone());
        for (rid, fail_url) in recoverable_notices.into_iter().take(6) {
            placeholders += 1;
            let recover_path = format!(
                "/wefeed-mobile-bff/subject-api/resource-position/v2?subjectId={enc}&resourceId={}&failUrl={}&failCode=404&resourceNum=0&isVip=true",
                encode_query_value(&rid),
                encode_query_value(&fail_url)
            );
            if let Ok(recovered_payload) = self.get_json(&recover_path).await {
                let (recovered, _) = parse_resource_items_with_referer(
                    &recovered_payload,
                    target_season,
                    target_episode,
                    &cfg.stream_referer,
                    Some(stream_ua),
                    fallback_cookie_ref,
                    cfg.allow_private_hosts,
                );
                for entry in recovered {
                    if entry.resource_id.is_none()
                        || entry.resource_id.as_deref() == Some(rid.as_str())
                    {
                        push_unique_entry(&mut entries, &mut seen, entry);
                    }
                }
            }
        }

        if let Ok(ref detail_payload) = detail_res {
            for entry in parse_resource_detectors_json(
                detail_payload,
                target_season,
                target_episode,
                &cfg.stream_referer,
                Some(stream_ua),
                fallback_cookie_ref,
                cfg.allow_private_hosts,
            ) {
                push_unique_entry(&mut entries, &mut seen, entry);
            }
        }

        let mut probed: Vec<(ParsedStreamEntry, ProbeOutcome)> = if cfg.probe_streams && !entries.is_empty() {
            probe_stream_entries(std::mem::take(&mut entries), cfg.allow_private_hosts, auth_token.as_deref()).await
        } else {
            entries.drain(..).map(|e| (e, ProbeOutcome::Unreachable)).collect()
        };

        let is_short_movie_preview = |e: &ParsedStreamEntry| {
            is_movie && e.duration_secs > 0 && e.duration_secs <= 1200
        };
        let has_full_playable = probed
            .iter()
            .any(|(e, outcome)| *outcome == ProbeOutcome::Playable && !is_short_movie_preview(e));
        let needs_fallback = if cfg.probe_streams {
            !has_full_playable
        } else {
            probed.is_empty() || probed.iter().all(|(e, _)| is_short_movie_preview(e))
        };

        if needs_fallback {
            let mut fallback_entries: Vec<ParsedStreamEntry> = Vec::new();
            let mut fallback_seen: HashSet<String> = probed
                .iter()
                .map(|(e, _)| {
                    e.source
                        .url
                        .split('?')
                        .next()
                        .unwrap_or(&e.source.url)
                        .to_string()
                })
                .collect();

            if !legacy_play_attempted {
                let legacy_path = if is_movie {
                    format!("/wefeed-mobile-bff/subject-api/play-info?subjectId={enc}")
                } else {
                    format!(
                        "/wefeed-mobile-bff/subject-api/play-info?subjectId={enc}&se={target_season}&ep={target_episode}"
                    )
                };
                if let Ok(legacy_payload) = self.get_json(&legacy_path).await {
                    placeholders += placeholder_stream_count(&legacy_payload);
                    let (found, _) = parse_play_info_with_notices(
                        &legacy_payload,
                        &cfg.stream_referer,
                        Some(stream_ua),
                        fallback_cookie_ref,
                        cfg.allow_private_hosts,
                    );
                    for entry in found {
                        push_unique_entry(&mut fallback_entries, &mut fallback_seen, entry);
                    }
                }
            }

            let mut probe_rids: Vec<String> = Vec::new();
            let mut seen_rids: HashSet<String> = HashSet::new();
            if let Ok(ref detail_payload) = detail_res {
                let data = detail_payload.get("data").unwrap_or(detail_payload);
                let subject = data.get("subject").unwrap_or(data);
                if let Some(detectors) = subject
                    .get("resourceDetectors")
                    .or_else(|| data.get("resourceDetectors"))
                    .and_then(Value::as_array)
                {
                    for det in detectors {
                        if let Some(rid) = det
                            .get("resourceId")
                            .or_else(|| det.get("id"))
                            .and_then(value_id_str)
                        {
                            if seen_rids.insert(rid.clone()) {
                                probe_rids.push(rid);
                            }
                        }
                    }
                }
            }

            if probe_rids.is_empty() {
                if let Ok(see_payload) = self
                    .get_json(&format!(
                        "/wefeed-mobile-bff/subject-api/see-list-v2?subjectId={enc}&page=1&pageSize=20&seeType=1"
                    ))
                    .await
                {
                    let see_data = see_payload.get("data").unwrap_or(&see_payload);
                    if let Some(items) = see_data
                        .get("items")
                        .or_else(|| see_data.get("list"))
                        .and_then(Value::as_array)
                    {
                        for item in items {
                            if let Some(rid) = item
                                .get("resourceId")
                                .or_else(|| item.get("id"))
                                .and_then(value_id_str)
                            {
                                if seen_rids.insert(rid.clone()) {
                                    probe_rids.push(rid);
                                }
                            }
                        }
                    }
                }
            }

            for rid in probe_rids.into_iter().take(5) {
                let enc_rid = encode_query_value(&rid);
                let probe_path = if is_movie {
                    format!(
                        "/wefeed-mobile-bff/subject-api/play-info?subjectId={enc}&resourceId={enc_rid}"
                    )
                } else {
                    format!(
                        "/wefeed-mobile-bff/subject-api/play-info?subjectId={enc}&resourceId={enc_rid}&se={target_season}&ep={target_episode}&season={target_season}&episode={target_episode}"
                    )
                };
                if let Ok(probe_payload) = self.get_json(&probe_path).await {
                    placeholders += placeholder_stream_count(&probe_payload);
                    let (found, notices) = parse_play_info_with_notices(
                        &probe_payload,
                        &cfg.stream_referer,
                        Some(stream_ua),
                        fallback_cookie_ref,
                        cfg.allow_private_hosts,
                    );
                    for entry in found {
                        push_unique_entry(&mut fallback_entries, &mut fallback_seen, entry);
                    }
                    for (n_rid, fail_url) in notices.into_iter().take(2) {
                        let recover_path = format!(
                            "/wefeed-mobile-bff/subject-api/resource-position/v2?subjectId={enc}&resourceId={}&failUrl={}&failCode=404&resourceNum=0&isVip=true",
                            encode_query_value(&n_rid),
                            encode_query_value(&fail_url)
                        );
                        if let Ok(recovered_payload) = self.get_json(&recover_path).await {
                            let (recovered, _) = parse_resource_items_with_referer(
                                &recovered_payload,
                                target_season,
                                target_episode,
                                &cfg.stream_referer,
                                Some(stream_ua),
                                fallback_cookie_ref,
                                cfg.allow_private_hosts,
                            );
                            for entry in recovered {
                                push_unique_entry(&mut fallback_entries, &mut fallback_seen, entry);
                            }
                        }
                    }
                    if !cfg.probe_streams && !fallback_entries.is_empty() {
                        break;
                    }
                }
            }

            if !fallback_entries.is_empty() {
                if cfg.probe_streams {
                    let newly_probed = probe_stream_entries(
                        fallback_entries,
                        cfg.allow_private_hosts,
                        auth_token.as_deref(),
                    )
                    .await;
                    probed.extend(newly_probed);
                } else {
                    probed.extend(
                        fallback_entries
                            .into_iter()
                            .map(|e| (e, ProbeOutcome::Unreachable)),
                    );
                }
            }
        }

        if cfg.probe_streams && probed.iter().any(|(_, o)| *o == ProbeOutcome::Playable) {
            probed.retain(|(_, o)| !matches!(o, ProbeOutcome::Rejected(_)));
        }

        for (entry, _) in &mut probed {
            if is_short_movie_preview(entry) && !entry.source.quality.contains("Preview") {
                entry.source.quality = format!("{} · Preview", entry.source.quality);
            }
        }

        probed.sort_by(|(a, ao), (b, bo)| {
            bo.rank()
                .cmp(&ao.rank())
                .then_with(|| (!is_short_movie_preview(b)).cmp(&(!is_short_movie_preview(a))))
                .then_with(|| b.resolution.cmp(&a.resolution))
                .then_with(|| b.duration_secs.cmp(&a.duration_secs))
                .then_with(|| b.size_bytes.cmp(&a.size_bytes))
        });

        let mut entries: Vec<ParsedStreamEntry> = probed.into_iter().map(|(e, _)| e).collect();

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
            .or(first_notice_rid)
        {
            let caps_path = if target_episode > 0 {
                format!(
                    "/wefeed-mobile-bff/subject-api/get-ext-captions?subjectId={enc}&resourceId={}&episode={target_episode}",
                    encode_query_value(&first_rid)
                )
            } else {
                format!(
                    "/wefeed-mobile-bff/subject-api/get-ext-captions?subjectId={enc}&resourceId={}",
                    encode_query_value(&first_rid)
                )
            };
            if let Ok(caps_payload) = self.get_json(&caps_path).await {
                let subs = parse_captions_json(&caps_payload);
                if !subs.is_empty() {
                    for entry in &mut entries {
                        let mut existing_urls: HashSet<String> = entry
                            .source
                            .subtitles
                            .iter()
                            .map(|s| s.url.clone())
                            .collect();
                        for sub in &subs {
                            if existing_urls.insert(sub.url.clone()) {
                                entry.source.subtitles.push(sub.clone());
                            }
                        }
                    }
                }
            }
        }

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
            client_build_cert_sha256: String::new(),
            client_build_salt: String::new(),
            gslb_package_name: String::new(),
            gslb_device_id: String::new(),
            app_id: String::new(),
            region: String::new(),
            user_agent: "WinStreamTest/1.0".to_string(),
            stream_user_agent: String::new(),
            stream_referer: "https://ref.example.com".to_string(),
            source: "ui",
            secret_source: "secretStore",
            config_error: None,
            allow_private_hosts: allow_private,
            probe_streams: false,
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
            for _ in 0..20 {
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
            for _ in 0..12 {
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
                            r#"{{"data":{{"streams":[{{"id":"s1","url":"https://cdn.example.com/{tag}.m3u8","resolutions":"1080"}}]}}}}"#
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
            client_build_cert_sha256: String::new(),
            client_build_salt: String::new(),
            gslb_package_name: String::new(),
            gslb_device_id: String::new(),
            app_id: String::new(),
            region: String::new(),
            user_agent: "AgentA/1.0".to_string(),
            stream_user_agent: String::new(),
            stream_referer: "https://ref-a.example/".to_string(),
            source: "ui",
            secret_source: "secretStore",
            config_error: None,
            allow_private_hosts: true,
            probe_streams: false,
        }));
        let media_arc: Arc<dyn MediaProvider> = provider.clone();

        let streams_a = media_arc.get_streams("1", None).await.expect("streams A");
        assert_eq!(streams_a[0].referer.as_deref(), Some("https://ref-a.example/"));
        assert_eq!(streams_a[0].user_agent.as_deref(), Some("ExoPlayerLib/2.19.1"));
        assert!(streams_a[0].url.ends_with("/A.m3u8"));

        // Update the SAME registered provider instance live to server B with base64-encoded key.
        let secret_b = decode_signing_key(&STANDARD.encode(b"beta-secret"), Some("base64")).unwrap();
        provider.update_config(MovieBoxConfig {
            hosts: vec![format!("http://{addr_b}")],
            signing_secret: Some(secret_b),
            secret_encoding: "base64".to_string(),
            client_build_cert_sha256: String::new(),
            client_build_salt: String::new(),
            gslb_package_name: String::new(),
            gslb_device_id: String::new(),
            app_id: String::new(),
            region: String::new(),
            user_agent: "AgentB/2.0".to_string(),
            stream_user_agent: "StreamAgentB/2.0".to_string(),
            stream_referer: "https://ref-b.example/".to_string(),
            source: "ui",
            secret_source: "secretStore",
            config_error: None,
            allow_private_hosts: true,
            probe_streams: false,
        });

        let streams_b = media_arc.get_streams("1", None).await.expect("streams B");
        assert_eq!(streams_b[0].referer.as_deref(), Some("https://ref-b.example/"));
        assert_eq!(streams_b[0].user_agent.as_deref(), Some("StreamAgentB/2.0"));
        assert!(streams_b[0].url.ends_with("/B.m3u8"));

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
            Some("application/json;charset=UTF-8"),
            &append_host_query_param(&format!(
                "http://{addr_b}/wefeed-mobile-bff/user-api/visitor-login"
            )),
            Some("{}"),
            ts_ms,
        )
        .unwrap();
        let wrong_sig = sign_canonical_v2(
            b"alpha-secret",
            "POST",
            Some("application/json"),
            Some("application/json;charset=UTF-8"),
            &append_host_query_param(&format!(
                "http://{addr_b}/wefeed-mobile-bff/user-api/visitor-login"
            )),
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
            client_build_cert_sha256: String::new(),
            client_build_salt: String::new(),
            gslb_package_name: String::new(),
            gslb_device_id: String::new(),
            app_id: String::new(),
            region: String::new(),
            user_agent: String::new(),
            stream_user_agent: String::new(),
            stream_referer: String::new(),
            source: "unconfigured",
            secret_source: "none",
            config_error: None,
            allow_private_hosts: false,
            probe_streams: false,
        });
        assert!(media_arc.search("dune").await.is_err());
    }

    #[tokio::test]
    async fn recovers_trap_clip_from_play_info_via_x_user_session_and_checks_v2_headers() {
        use std::collections::HashMap;
        use std::sync::Mutex;
        type CapturedHeaderLog = Arc<Mutex<Vec<(String, HashMap<String, String>)>>>;
        let seen_headers: CapturedHeaderLog = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = seen_headers.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..32 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("").to_string();
                let mut hdrs = HashMap::new();
                for line in req.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        hdrs.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                seen_clone.lock().unwrap().push((first_line.clone(), hdrs));

                let (extra_hdr, body) = if first_line.contains("visitor-login") {
                    ("", r#"{"data":{}}"#)
                } else if first_line.contains("/wefeed-mobile-bff/home") {
                    (
                        "x-user: {\"token\":\"hdr.eyJ1c2VySWQiOiI5OSIsImV4cCI6NDEwMjQ0NDgwMH0.sig\",\"userId\":\"99\"}\r\n",
                        r#"{"data":{"operatingList":[{"subjects":[{"subjectId":"10","title":"Film","subjectType":1},{"subjectId":"20","title":"Show","subjectType":2}]}]}}"#,
                    )
                } else if first_line.contains("play-info/v2") {
                    (
                        "",
                        r#"{"data":{"streams":[{"id":"r77","url":"https://macdn.aoneroom.com/other/2026/10/10/80da52722ee7de7a4303290af6783424.mp4","resolutions":"1080"}]}}"#,
                    )
                } else if first_line.contains("resource-position/v2") {
                    (
                        "",
                        r#"{"data":{"list":[{"resourceLink":"https://cdn.example.com/real-movie.mp4","resolution":1080,"size":123456789,"signCookie":"Edge=123;"}]}}"#,
                    )
                } else if first_line.contains("get-ext-captions") {
                    (
                        "",
                        r#"{"data":{"extCaptions":[{"url":"https://cdn.example.com/en.srt","lanName":"English","size":5000}]}}"#,
                    )
                } else {
                    ("", r#"{"data":{"list":[]}}"#)
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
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
        assert_eq!(provider.supported_feeds(), (true, true, true));

        let streams = provider.get_streams("10", None).await.expect("recovered stream");
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://cdn.example.com/real-movie.mp4");
        assert_eq!(
            streams[0].headers.get("Cookie").map(String::as_str),
            Some("Edge=123")
        );
        assert_eq!(streams[0].subtitles.len(), 1);

        let recorded = seen_headers.lock().unwrap().clone();
        let (_, play_hdrs) = recorded
            .iter()
            .find(|(line, _)| line.contains("play-info/v2"))
            .expect("play-info/v2 request recorded");
        assert_eq!(play_hdrs.get("x-sign-version").map(String::as_str), Some("2.0"));
        assert_eq!(play_hdrs.get("x-m-version").map(String::as_str), Some("4.0.02"));
        assert_eq!(
            play_hdrs.get("content-type").map(String::as_str),
            Some("application/json;charset=UTF-8")
        );
        assert!(play_hdrs
            .get("x-client-build")
            .is_some_and(|v| v.contains('.')));
        assert_eq!(
            play_hdrs.get("authorization").map(String::as_str),
            Some("Bearer hdr.eyJ1c2VySWQiOiI5OSIsImV4cCI6NDEwMjQ0NDgwMH0.sig")
        );

        let (_, caps_hdrs) = recorded
            .iter()
            .find(|(line, _)| line.contains("get-ext-captions"))
            .expect("get-ext-captions request recorded");
        assert_eq!(caps_hdrs.get("x-m-version").map(String::as_str), Some("11.7.0"));
        assert_eq!(caps_hdrs.get("x-play-mode").map(String::as_str), Some("2"));
        assert_eq!(caps_hdrs.get("x-client-status").map(String::as_str), Some("0"));
        assert_eq!(caps_hdrs.get("lang").map(String::as_str), Some("en"));
        assert_eq!(caps_hdrs.get("os").map(String::as_str), Some("android"));
        assert!(caps_hdrs
            .get("x-client-token")
            .is_some_and(|v| v.contains(',')));

        let (_, home_hdrs) = recorded
            .iter()
            .find(|(line, _)| line.contains("/wefeed-mobile-bff/home"))
            .expect("anonymous home bootstrap request recorded");
        assert_eq!(
            home_hdrs.get("x-m-version").map(String::as_str),
            Some("4.0.03.0930.03")
        );
        assert_eq!(home_hdrs.get("x-client-status").map(String::as_str), Some("1"));

        let movies = provider.get_feed("movies").await.expect("movies feed");
        assert_eq!(movies.len(), 1);
        assert_eq!(movies[0].title, "Film");
        let series = provider.get_feed("series").await.expect("series feed");
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].title, "Show");
    }

    #[tokio::test]
    async fn falls_back_to_resource_detectors_when_play_info_and_resources_are_empty() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..32 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("visitor-login") {
                    r#"{"data":{"token":"hdr.eyJ1c2VySWQiOiI1IiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#
                } else if first_line.contains("subject-api/get?") {
                    r#"{"data":{"subject":{"subjectId":"55","resourceDetectors":[{"resourceId":"d1","name":"Detector","resolutionList":[{"resolution":720,"resourceLink":"https://cdn.example.com/detector-720.mp4"}]}]}}}"#
                } else {
                    r#"{"data":{"streams":[],"list":[]}}"#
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
        let streams = provider.get_streams("55", None).await.expect("detector fallback");
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://cdn.example.com/detector-720.mp4");
        assert!(streams[0].quality.contains("Detector"));
    }

    #[tokio::test]
    async fn sends_salted_client_build_gslb_sign_appid_and_region_headers() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        use std::collections::HashMap;
        use std::sync::Mutex;

        assert!(validate_moviebox_header_field("Salt", "ok\r\nbad", 256).is_err());
        assert!(validate_moviebox_header_field("Region", "US", 64).is_ok());

        let captured: Arc<Mutex<Vec<HashMap<String, String>>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = captured.clone();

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
                let first_line = req.lines().next().unwrap_or("");
                let mut hdrs = HashMap::new();
                for line in req.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        hdrs.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                captured_clone.lock().unwrap().push(hdrs);

                let body = if first_line.contains("visitor-login") {
                    r#"{"data":{"token":"hdr.eyJ1c2VySWQiOiIxIiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#
                } else {
                    r#"{"data":{"results":[]}}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let cert = "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff";
        let salt = "my-custom-salt";
        let pkg = "com.example.client";
        let dev = "fedcba9876543210fedcba9876543210";
        let b64_secret = STANDARD.encode(b"gateway-secret-bytes");
        let decoded_secret = decode_signing_key(&b64_secret, Some("base64")).unwrap();

        let provider = MovieBoxNativeProvider::new(MovieBoxConfig {
            hosts: vec![format!("http://{addr}")],
            signing_secret: Some(decoded_secret),
            secret_encoding: "base64".to_string(),
            client_build_cert_sha256: cert.to_string(),
            client_build_salt: salt.to_string(),
            gslb_package_name: pkg.to_string(),
            gslb_device_id: dev.to_string(),
            app_id: "custom-app-id".to_string(),
            region: "IN".to_string(),
            user_agent: "WinStreamTest/1.0".to_string(),
            stream_user_agent: String::new(),
            stream_referer: String::new(),
            source: "ui",
            secret_source: "secretStore",
            config_error: None,
            allow_private_hosts: true,
            probe_streams: false,
        });

        let _ = provider.search("test").await.expect("search succeeds");
        let first_hdrs = captured.lock().unwrap()[0].clone();

        let ts: u64 = first_hdrs
            .get("x-timestamp")
            .expect("x-timestamp header")
            .parse()
            .unwrap();
        let expected_build = generate_x_client_build_with_salt(ts, cert, salt);
        assert_eq!(
            first_hdrs.get("x-client-build").map(String::as_str),
            Some(expected_build.as_str())
        );

        let expected_gslb = generate_gslb_sign(pkg, dev);
        assert_eq!(
            first_hdrs.get("x-gslb-sign").map(String::as_str),
            Some(expected_gslb.as_str())
        );
        assert_eq!(
            first_hdrs.get("appid").map(String::as_str),
            Some("custom-app-id")
        );
        assert_eq!(first_hdrs.get("region").map(String::as_str), Some("IN"));

        let info_json: Value = serde_json::from_str(
            first_hdrs.get("x-client-info").expect("x-client-info"),
        )
        .expect("valid x-client-info json");
        assert!(!first_hdrs.contains_key("appkey"));
        assert_eq!(info_json.get("version_code").and_then(Value::as_i64), Some(50020132));
        assert_eq!(
            info_json.get("version_name").and_then(Value::as_str),
            Some("4.0.03.0930.03")
        );
        assert_eq!(info_json.get("install_ch").and_then(Value::as_str), Some("ps"));
        assert_eq!(info_json.get("install_store").and_then(Value::as_str), Some("ps"));
        assert_eq!(info_json.get("sp_code").and_then(Value::as_str), Some("40401"));
        assert_eq!(info_json.get("X-Play-Mode").and_then(Value::as_str), Some("2"));
        assert_eq!(info_json.get("package_name").and_then(Value::as_str), Some(pkg));
        assert_eq!(info_json.get("device_id").and_then(Value::as_str), Some(dev));
        assert_eq!(
            info_json.get("X-Client-Build").and_then(Value::as_str),
            Some(expected_build.as_str())
        );

        let sig = first_hdrs.get("x-tr-signature").expect("x-tr-signature");
        let expected_sig = sign_canonical_v2(
            b"gateway-secret-bytes",
            "POST",
            Some("application/json"),
            Some("application/json;charset=UTF-8"),
            &append_host_query_param(&format!(
                "http://{addr}/wefeed-mobile-bff/user-api/visitor-login"
            )),
            Some("{}"),
            ts,
        )
        .unwrap();
        assert_eq!(sig, &expected_sig);

        // Verify blank gslb_device_id falls back to the provider's generated 32-hex device ID.
        let mut fallback_cfg = provider.config_snapshot();
        fallback_cfg.gslb_device_id.clear();
        let fallback_hdrs = provider
            .build_headers(
                &fallback_cfg,
                b"gateway-secret-bytes",
                "GET",
                &format!("http://{addr}/wefeed-mobile-bff/home"),
                None,
                None,
            )
            .expect("build_headers with auto device id");
        let expected_fallback_gslb = generate_gslb_sign(pkg, &provider.default_device_id);
        assert_eq!(provider.default_device_id.len(), 32);
        assert_eq!(
            fallback_hdrs.get("x-gslb-sign").and_then(|v| v.to_str().ok()),
            Some(expected_fallback_gslb.as_str())
        );
        let fallback_info: Value = serde_json::from_str(
            fallback_hdrs
                .get("x-client-info")
                .and_then(|v| v.to_str().ok())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            fallback_info.get("device_id").and_then(Value::as_str),
            Some(provider.default_device_id.as_str())
        );
    }

    #[tokio::test]
    async fn heals_404_prefix_appends_host_param_and_parses_multi_group_search() {
        use std::sync::Mutex;

        let seen_requests: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = seen_requests.clone();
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
                let mut sig = String::new();
                for line in req.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("x-tr-signature") {
                            sig = v.trim().to_string();
                        }
                    }
                }
                seen_clone.lock().unwrap().push((first_line.clone(), sig));

                let (status, body) = if first_line.contains("visitor-login") {
                    (
                        "200 OK",
                        r#"{"code":0,"data":{"token":"hdr.eyJ1c2VySWQiOiI3IiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#,
                    )
                } else if first_line.starts_with("POST /wefeed-mobile-bff/subject-api/search/v2") {
                    ("404 Not Found", r#"{"error":"404 page not found"}"#)
                } else if first_line.starts_with("POST /subject-api/search/v2") {
                    (
                        "200 OK",
                        r#"{"code":0,"data":{"results":[{"subjects":[]},{"subjects":[{"subjectId":"77","title":"Healed Result","poster":{"url":"//img.example.com/h.jpg"}}]}]}}"#,
                    )
                } else {
                    ("200 OK", r#"{"code":0,"data":{}}"#)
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
        let results = provider.search("healed").await.expect("404 path heal should succeed");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Healed Result");
        assert_eq!(results[0].poster, "https://img.example.com/h.jpg");

        let log = seen_requests.lock().unwrap().clone();
        let healed_req = log
            .iter()
            .find(|(line, _)| line.starts_with("POST /subject-api/search/v2"))
            .expect("healed path without /wefeed-mobile-bff must be requested");
        assert!(healed_req.0.contains(&format!("host=127.0.0.1:{}", addr.port())));
        assert!(!healed_req.1.is_empty());
    }

    #[tokio::test]
    async fn probes_resource_ids_from_see_list_formats_root_cookie_and_handles_code_errors_and_403_failover() {
        let listener_bad = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_bad = listener_bad.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..6 {
                let Ok((mut stream, _)) = listener_bad.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let listener_ok = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_ok = listener_ok.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..16 {
                let Ok((mut stream, _)) = listener_ok.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (extra_hdr, body) = if first_line.contains("visitor-login") {
                    (
                        "Set-Cookie: signCookie=sess_cookie_val; Path=/\r\n",
                        r#"{"code":0,"data":{"token":"hdr.eyJ1c2VySWQiOiIzIiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#,
                    )
                } else if first_line.contains("search/v2") {
                    ("", r#"{"code":500,"msg":"search backend error"}"#)
                } else if first_line.contains("subject-api/search?") {
                    (
                        "",
                        r#"{"code":0,"data":{"items":[{"subjectId":"88","title":"Fallback Search"}]}}"#,
                    )
                } else if first_line.contains("see-list-v2") {
                    ("", r#"{"code":0,"data":{"items":[{"id":"rid-999"}]}}"#)
                } else if first_line.contains("resourceId=rid-999") {
                    (
                        "",
                        r#"{"code":0,"signCookie":"root_ck","data":{"streams":[{"id":"rid-999","url":"https://cdn.example.com/via-rid.mp4","resolutions":"1080"}]}}"#,
                    )
                } else if first_line.contains("play-info/v2") {
                    ("", r#"{"code":0,"data":{"streams":[]}}"#)
                } else {
                    ("", r#"{"code":0,"data":{"list":[],"items":[]}}"#)
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider = MovieBoxNativeProvider::new(MovieBoxConfig {
            hosts: vec![format!("http://{addr_bad}"), format!("http://{addr_ok}")],
            signing_secret: Some(b"test-secret".to_vec()),
            secret_encoding: "utf8".to_string(),
            client_build_cert_sha256: String::new(),
            client_build_salt: String::new(),
            gslb_package_name: String::new(),
            gslb_device_id: String::new(),
            app_id: String::new(),
            region: String::new(),
            user_agent: "WinStream/0.3.5".to_string(),
            stream_user_agent: String::new(),
            stream_referer: "https://ref.example/".to_string(),
            source: "ui",
            secret_source: "secretStore",
            config_error: None,
            allow_private_hosts: true,
            probe_streams: false,
        });

        // 403 on host 0 fails over to host 1; code=500 on search/v2 falls back to /search
        let search_items = provider.search("fallback").await.expect("fallback search");
        assert_eq!(search_items.len(), 1);
        assert_eq!(search_items[0].title, "Fallback Search");

        let streams = provider
            .get_streams("88", None)
            .await
            .expect("recovers stream via see-list-v2 resourceId probe");
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://cdn.example.com/via-rid.mp4");
        assert_eq!(
            streams[0].headers.get("Cookie").map(String::as_str),
            Some("signCookie=root_ck")
        );
        assert_eq!(streams[0].user_agent.as_deref(), Some("ExoPlayerLib/2.19.1"));
    }

    #[tokio::test]
    async fn probes_streams_heals_403_headers_filters_dead_hd_and_triggers_fallback() {
        // Mock CDN that serves:
        // - /heal-1080.mp4: 403 if Referer or Cookie is sent, 200 if stripped
        // - /dead-1080.mp4: always 403
        // - /ok-480.mp4: always 200
        // - /fallback-720.mp4: always 200
        let cdn_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cdn_addr = cdn_listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..32 {
                let Ok((mut stream, _)) = cdn_listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("");
                let has_referer = req
                    .lines()
                    .skip(1)
                    .any(|l| l.to_ascii_lowercase().starts_with("referer:"));
                let has_cookie = req
                    .lines()
                    .skip(1)
                    .any(|l| l.to_ascii_lowercase().starts_with("cookie:"));

                let status = if first_line.contains("/heal-1080.m3u8") {
                    if has_referer || has_cookie {
                        "403 Forbidden"
                    } else {
                        "200 OK"
                    }
                } else if first_line.contains("/dead-1080.mp4") {
                    "403 Forbidden"
                } else {
                    "200 OK"
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: video/mp4\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let api_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = api_listener.local_addr().unwrap();
        let cdn_base = format!("http://{cdn_addr}");
        tokio::spawn(async move {
            for _ in 0..32 {
                let Ok((mut stream, _)) = api_listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("visitor-login") {
                    r#"{"code":0,"data":{"token":"hdr.eyJ1c2VySWQiOiIxIiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#.to_string()
                } else if first_line.contains("subjectId=heal") && first_line.contains("play-info/v2") {
                    format!(
                        r#"{{"code":0,"data":{{"signCookie":"bad_ck","streams":[{{"id":"h1","url":"{cdn_base}/heal-1080.m3u8","resolutions":"1080"}}]}}}}"#
                    )
                } else if first_line.contains("subjectId=filter") && first_line.contains("play-info/v2") {
                    format!(
                        r#"{{"code":0,"data":{{"streams":[{{"id":"d1","url":"{cdn_base}/dead-1080.mp4","resolutions":"1080"}},{{"id":"o1","url":"{cdn_base}/ok-480.mp4","resolutions":"480"}}]}}}}"#
                    )
                } else if first_line.contains("subjectId=fb") && first_line.contains("play-info/v2") {
                    format!(
                        r#"{{"code":0,"data":{{"streams":[{{"id":"d2","url":"{cdn_base}/dead-1080.mp4","resolutions":"1080"}}]}}}}"#
                    )
                } else if first_line.contains("subjectId=fb") && first_line.contains("see-list-v2") {
                    r#"{"code":0,"data":{"items":[{"id":"alt-720"}]}}"#.to_string()
                } else if first_line.contains("subjectId=fb") && first_line.contains("resourceId=alt-720") {
                    format!(
                        r#"{{"code":0,"data":{{"streams":[{{"id":"alt-720","url":"{cdn_base}/fallback-720.mp4","resolutions":"720"}}]}}}}"#
                    )
                } else {
                    r#"{"code":0,"data":{"streams":[],"list":[],"items":[]}}"#.to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let mut cfg = test_config(
            vec![format!("http://{api_addr}")],
            Some(b"test-secret".to_vec()),
            true,
        );
        cfg.probe_streams = true;
        let provider = MovieBoxNativeProvider::new(cfg);

        // 1. Header auto-healing strips blocking Referer + Cookie on 1080p stream.
        let healed = provider.get_streams("heal", None).await.expect("healed 1080p");
        assert_eq!(healed.len(), 1);
        assert!(healed[0].url.ends_with("/heal-1080.m3u8"));
        assert_eq!(healed[0].referer, None);
        assert!(!healed[0].headers.contains_key("Cookie"));

        // 2. Dead 1080p (always 403) is dropped when playable 480p exists.
        let filtered = provider.get_streams("filter", None).await.expect("filtered streams");
        assert_eq!(filtered.len(), 1);
        assert!(filtered[0].url.ends_with("/ok-480.mp4"));

        // 3. Single dead 1080p (403) triggers see-list-v2 fallback and returns playable 720p.
        let fb = provider.get_streams("fb", None).await.expect("fallback 720p");
        assert_eq!(fb.len(), 1);
        assert!(fb[0].url.ends_with("/fallback-720.mp4"));
    }

    #[tokio::test]
    async fn omits_se_and_ep_for_movies_on_play_info_v2_and_legacy_play_info() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..32 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let has_se_or_ep = first_line.contains("se=") || first_line.contains("ep=");
                let body = if first_line.contains("visitor-login") {
                    r#"{"code":0,"data":{"token":"hdr.eyJ1c2VySWQiOiIxIiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#
                } else if first_line.contains("subject-api/get?") && first_line.contains("subjectId=m1") {
                    r#"{"code":0,"data":{"subject":{"subjectId":"m1","subjectType":1}}}"#
                } else if first_line.contains("subject-api/get?") && first_line.contains("subjectId=m2") {
                    r#"{"code":0,"data":{"subject":{"subjectId":"m2","subjectType":1}}}"#
                } else if first_line.contains("subject-api/get?") && first_line.contains("subjectId=s1") {
                    r#"{"code":0,"data":{"subject":{"subjectId":"s1","subjectType":2}}}"#
                } else if first_line.contains("play-info/v2") && first_line.contains("subjectId=m1") {
                    if has_se_or_ep {
                        r#"{"code":0,"data":{"streams":[]}}"#
                    } else {
                        r#"{"code":0,"data":{"streams":[{"id":"m1-ok","url":"https://cdn.example.com/m1-v2.mp4","resolutions":"1080"}]}}"#
                    }
                } else if first_line.contains("play-info?") && first_line.contains("subjectId=m2") {
                    if has_se_or_ep {
                        r#"{"code":0,"data":{"streams":[]}}"#
                    } else {
                        r#"{"code":0,"data":{"streams":[{"id":"m2-ok","url":"https://cdn.example.com/m2-legacy.mp4","resolutions":"720"}]}}"#
                    }
                } else if first_line.contains("play-info?") && first_line.contains("subjectId=s1") {
                    if first_line.contains("se=2") && first_line.contains("ep=3") {
                        r#"{"code":0,"data":{"streams":[{"id":"s1-ok","url":"https://cdn.example.com/s1-e3.mp4","resolutions":"1080"}]}}"#
                    } else {
                        r#"{"code":0,"data":{"streams":[]}}"#
                    }
                } else {
                    r#"{"code":0,"data":{"streams":[],"list":[],"items":[]}}"#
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

        let m1 = provider
            .get_streams("m1", Some("1:1"))
            .await
            .expect("movie with stray episode_id re-queries play-info/v2 without se/ep");
        assert_eq!(m1.len(), 1);
        assert_eq!(m1[0].url, "https://cdn.example.com/m1-v2.mp4");

        let m2 = provider
            .get_streams("m2", None)
            .await
            .expect("movie falls back to legacy play-info without se/ep");
        assert_eq!(m2.len(), 1);
        assert_eq!(m2[0].url, "https://cdn.example.com/m2-legacy.mp4");

        let s1 = provider
            .get_streams("s1", Some("2:3"))
            .await
            .expect("series passes se/ep to legacy play-info");
        assert_eq!(s1.len(), 1);
        assert_eq!(s1[0].url, "https://cdn.example.com/s1-e3.mp4");
    }

    #[tokio::test]
    async fn fetches_sectioned_home_movies_and_series_catalogs_from_tab_operating() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..24 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("visitor-login") {
                    r#"{"code":0,"data":{"token":"hdr.eyJ1c2VySWQiOiIxIiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#
                } else if first_line.contains("tab-operating") && first_line.contains("tabId=1&") {
                    r#"{"code":0,"data":{"list":[{"title":"Hero Spotlight","banner":{"banners":[{"subjectId":"b1","title":"Spotlight Film","subjectType":1}]}},{"title":"Trending Now","items":[{"subjectId":"t1","title":"Trend One","subjectType":1,"genre":"Action,Thriller"}]}]}}"#
                } else if first_line.contains("tab-operating") && first_line.contains("tabId=2&") {
                    r#"{"code":0,"data":{"list":[{"title":"Top Movies","subjects":[{"subjectId":"m1","title":"Movie One","subjectType":1}]}]}}"#
                } else if first_line.contains("tab-operating") && first_line.contains("tabId=5&") {
                    r#"{"code":0,"data":{"list":[]}}"#
                } else if first_line.contains("tab-operating") && first_line.contains("tabId=19&") {
                    r#"{"code":0,"data":{"list":[{"title":"Western TV","subjects":[{"subjectId":"tv1","title":"Series One","subjectType":2}]}]}}"#
                } else {
                    r#"{"code":0,"data":{"list":[]}}"#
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

        let home = provider.get_feed("home").await.expect("home feed");
        assert_eq!(home.len(), 2);
        assert_eq!(home[0].id, "b1");
        assert_eq!(home[0].section.as_deref(), Some("Hero Spotlight"));
        assert_eq!(home[1].id, "t1");
        assert_eq!(home[1].section.as_deref(), Some("Trending Now"));
        assert_eq!(home[1].genres, vec!["Action".to_string(), "Thriller".to_string()]);

        let movies = provider.get_feed("movies").await.expect("movies feed");
        assert_eq!(movies.len(), 1);
        assert_eq!(movies[0].id, "m1");
        assert_eq!(movies[0].media_type, "movie");

        let series = provider.get_feed("series").await.expect("series feed fallback to tab 19");
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].id, "tv1");
        assert_eq!(series[0].media_type, "tv");
        assert_eq!(series[0].section.as_deref(), Some("Western TV"));
    }

    #[tokio::test]
    async fn labels_short_movie_previews_triggers_fallback_and_ranks_full_length_first() {
        let cdn_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cdn_addr = cdn_listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..24 {
                let Ok((mut stream, _)) = cdn_listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let resp = "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let api_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = api_listener.local_addr().unwrap();
        let cdn_base = format!("http://{cdn_addr}");
        tokio::spawn(async move {
            for _ in 0..24 {
                let Ok((mut stream, _)) = api_listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("visitor-login") {
                    r#"{"code":0,"data":{"token":"hdr.eyJ1c2VySWQiOiIxIiwiZXhwIjo0MTAyNDQ0ODAwfQ.sig"}}"#.to_string()
                } else if first_line.contains("play-info/v2") {
                    format!(
                        r#"{{"code":0,"data":{{"streams":[{{"id":"prev1","url":"{cdn_base}/preview-1080.mp4","resolutions":"1080","codecName":"hevc","size":"53477376","duration":900}}]}}}}"#
                    )
                } else if first_line.contains("see-list-v2") {
                    r#"{"code":0,"data":{"items":[{"id":"full-480"}]}}"#.to_string()
                } else if first_line.contains("resourceId=full-480") {
                    format!(
                        r#"{{"code":0,"data":{{"streams":[{{"id":"full-480","url":"{cdn_base}/full-480.mp4","resolutions":"480","codecName":"h264","size":"1288490188","duration":9300}}]}}}}"#
                    )
                } else {
                    r#"{"code":0,"data":{"streams":[],"list":[],"items":[]}}"#.to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let mut cfg = test_config(
            vec![format!("http://{api_addr}")],
            Some(b"test-secret".to_vec()),
            true,
        );
        cfg.probe_streams = true;
        let provider = MovieBoxNativeProvider::new(cfg);

        let streams = provider
            .get_streams("movie-preview-test", None)
            .await
            .expect("returns full-length ahead of preview");
        assert_eq!(streams.len(), 2);
        assert!(streams[0].url.ends_with("/full-480.mp4"));
        assert!(streams[0].quality.contains("2h 35m"));
        assert!(!streams[0].quality.contains("Preview"));
        assert!(streams[1].url.ends_with("/preview-1080.mp4"));
        assert!(streams[1].quality.contains("15m"));
        assert!(streams[1].quality.contains("Preview"));
    }
}
