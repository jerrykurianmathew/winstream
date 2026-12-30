use crate::providers::configurable::decode_signing_key;
use crate::providers::native::is_public_https_or_http_url;
use serde::{Deserialize, Serialize};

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

