use serde::{Deserialize, Serialize};
use std::collections::HashMap;

fn default_version() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

fn default_kind() -> String {
    "json_rest".to_string()
}

fn default_encoding() -> String {
    "hex".to_string()
}

fn default_items_path() -> String {
    "items".to_string()
}

fn default_id_path() -> String {
    "id".to_string()
}

fn default_title_path() -> String {
    "title".to_string()
}

fn default_poster_path() -> String {
    "poster".to_string()
}

fn default_media_type_path() -> String {
    "type".to_string()
}

fn default_year_path() -> String {
    "year".to_string()
}

fn default_description_path() -> String {
    "description".to_string()
}

fn default_episodes_path() -> String {
    "episodes".to_string()
}

fn default_episode_id_path() -> String {
    "id".to_string()
}

fn default_season_path() -> String {
    "season".to_string()
}

fn default_episode_num_path() -> String {
    "episode".to_string()
}

fn default_episode_title_path() -> String {
    "title".to_string()
}

fn default_streams_path() -> String {
    "streams".to_string()
}

fn default_stream_url_path() -> String {
    "url".to_string()
}

fn default_quality_path() -> String {
    "quality".to_string()
}

fn default_referer_path() -> String {
    "referer".to_string()
}

fn default_user_agent_path() -> String {
    "userAgent".to_string()
}

fn default_subtitles_path() -> String {
    "subtitles".to_string()
}

fn default_subtitle_url_path() -> String {
    "url".to_string()
}

fn default_subtitle_lang_path() -> String {
    "lang".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProvidersConfigFile {
    #[serde(default = "default_version")]
    pub version: u32,
    pub providers: Vec<ProviderConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthConfig {
    /// "GET" | "POST" (default "POST")
    #[serde(default)]
    pub method: Option<String>,
    /// e.g. "/api/v1/guest-login"
    pub path: String,
    #[serde(default)]
    pub body_template: Option<String>,
    #[serde(default)]
    pub headers: Option<HashMap<String, String>>,
    /// Dot-path to extract token from auth response, e.g. "data.token"
    pub token_json_path: String,
    /// Header to attach token to, e.g. "Authorization"
    pub inject_header: String,
    /// Optional prefix before token, e.g. "Bearer "
    #[serde(default)]
    pub token_prefix: Option<String>,
    /// Cache duration in seconds (default 1800)
    #[serde(default)]
    pub ttl_seconds: Option<u64>,
    /// Skip request signature generation on the pre-flight auth call
    #[serde(default)]
    pub skip_signing: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub endpoints: ProviderEndpoints,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub field_mappings: FieldMappings,
    #[serde(default)]
    pub signing: Option<SigningConfig>,
    #[serde(default)]
    pub auth: Option<AuthConfig>,
    #[serde(default)]
    pub build_tag_prefix: Option<String>,
    #[serde(default)]
    pub build_tag_suffix: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum EndpointSpec {
    Path(String),
    Detailed {
        path: String,
        #[serde(default)]
        method: Option<String>,
        #[serde(default)]
        body_template: Option<String>,
        #[serde(default)]
        headers: Option<HashMap<String, String>>,
        #[serde(default)]
        skip_signing: Option<bool>,
    },
}

impl Default for EndpointSpec {
    fn default() -> Self {
        Self::Path(String::new())
    }
}

impl EndpointSpec {
    pub fn path(&self) -> &str {
        match self {
            Self::Path(p) => p.as_str(),
            Self::Detailed { path, .. } => path.as_str(),
        }
    }

    pub fn method(&self) -> &str {
        match self {
            Self::Path(_) => "GET",
            Self::Detailed { method, .. } => match method.as_deref() {
                Some(m) if m.eq_ignore_ascii_case("POST") => "POST",
                _ => "GET",
            },
        }
    }

    pub fn body_template(&self) -> Option<&str> {
        match self {
            Self::Path(_) => None,
            Self::Detailed { body_template, .. } => body_template
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        }
    }

    pub fn headers(&self) -> Option<&HashMap<String, String>> {
        match self {
            Self::Path(_) => None,
            Self::Detailed { headers, .. } => headers.as_ref(),
        }
    }

    pub fn skip_signing(&self) -> bool {
        match self {
            Self::Path(_) => false,
            Self::Detailed { skip_signing, .. } => skip_signing.unwrap_or(false),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderEndpoints {
    #[serde(default)]
    pub search: EndpointSpec,
    #[serde(default)]
    pub details: EndpointSpec,
    #[serde(default)]
    pub seasons: Option<EndpointSpec>,
    #[serde(default)]
    pub streams: EndpointSpec,
    #[serde(default)]
    pub home: Option<EndpointSpec>,
    #[serde(default)]
    pub movies: Option<EndpointSpec>,
    #[serde(default)]
    pub series: Option<EndpointSpec>,
    #[serde(default)]
    pub captions: Option<EndpointSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SigningConfig {
    /// Supported: "hmac-md5" | "hmac-sha256"
    pub algorithm: String,
    /// Supported: "hex" (default) | "base64"
    #[serde(default = "default_encoding")]
    pub encoding: String,
    pub header_name: String,
    #[serde(default)]
    pub timestamp_header: Option<String>,
    pub secret_key: String,
    /// Supported: "utf8" (default) | "base64"
    #[serde(default)]
    pub secret_key_encoding: Option<String>,
    /// Supported: "template" (default) | "canonical_v2"
    #[serde(default)]
    pub mode: Option<String>,
    /// Format for the final header value, e.g. "{timestamp_ms}|2|{signature}" (default "{signature}")
    #[serde(default)]
    pub header_format: Option<String>,
    /// Max body bytes to MD5-hash in canonical_v2 mode (default 102400)
    #[serde(default)]
    pub body_hash_max_bytes: Option<usize>,
    /// Template tokens (when mode is "template"): {timestamp}, {timestamp_ms}, {path}, {query}, {method}, {body}
    #[serde(default)]
    pub format: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldMappings {
    #[serde(default = "default_items_path")]
    pub search_items: String,
    #[serde(default = "default_id_path")]
    pub id: String,
    #[serde(default = "default_title_path")]
    pub title: String,
    #[serde(default = "default_poster_path")]
    pub poster: String,
    #[serde(default = "default_media_type_path")]
    pub media_type: String,
    #[serde(default = "default_year_path")]
    pub year: String,
    #[serde(default = "default_description_path")]
    pub description: String,
    #[serde(default = "default_episodes_path")]
    pub episodes: String,
    #[serde(default = "default_episode_id_path")]
    pub episode_id: String,
    #[serde(default = "default_season_path")]
    pub season: String,
    #[serde(default = "default_episode_num_path")]
    pub episode: String,
    #[serde(default = "default_episode_title_path")]
    pub episode_title: String,
    #[serde(default = "default_streams_path")]
    pub streams: String,
    #[serde(default = "default_stream_url_path")]
    pub stream_url: String,
    #[serde(default = "default_quality_path")]
    pub quality: String,
    #[serde(default = "default_referer_path")]
    pub referer: String,
    #[serde(default = "default_user_agent_path")]
    pub user_agent: String,
    #[serde(default = "default_subtitles_path")]
    pub subtitles: String,
    #[serde(default = "default_subtitle_url_path")]
    pub subtitle_url: String,
    #[serde(default = "default_subtitle_lang_path")]
    pub subtitle_lang: String,
    #[serde(default)]
    pub details_root: Option<String>,
    #[serde(default)]
    pub seasons_path: Option<String>,
    #[serde(default)]
    pub season_number_field: Option<String>,
    #[serde(default)]
    pub season_max_ep_field: Option<String>,
    #[serde(default)]
    pub stream_cookie: Option<String>,
    #[serde(default)]
    pub stream_headers: Option<String>,
    #[serde(default)]
    pub stream_format: Option<String>,
    #[serde(default)]
    pub exclude_formats: Option<Vec<String>>,
    #[serde(default)]
    pub stream_size_mb: Option<String>,
    #[serde(default)]
    pub min_size_mb: Option<f64>,
    #[serde(default)]
    pub home_items: Option<String>,
    #[serde(default)]
    pub captions_path: Option<String>,
}

impl Default for FieldMappings {
    fn default() -> Self {
        Self {
            search_items: default_items_path(),
            id: default_id_path(),
            title: default_title_path(),
            poster: default_poster_path(),
            media_type: default_media_type_path(),
            year: default_year_path(),
            description: default_description_path(),
            episodes: default_episodes_path(),
            episode_id: default_episode_id_path(),
            season: default_season_path(),
            episode: default_episode_num_path(),
            episode_title: default_episode_title_path(),
            streams: default_streams_path(),
            stream_url: default_stream_url_path(),
            quality: default_quality_path(),
            referer: default_referer_path(),
            user_agent: default_user_agent_path(),
            subtitles: default_subtitles_path(),
            subtitle_url: default_subtitle_url_path(),
            subtitle_lang: default_subtitle_lang_path(),
            details_root: None,
            seasons_path: None,
            season_number_field: None,
            season_max_ep_field: None,
            stream_cookie: None,
            stream_headers: None,
            stream_format: None,
            exclude_formats: None,
            stream_size_mb: None,
            min_size_mb: None,
            home_items: None,
            captions_path: None,
        }
    }
}

const BUNDLED_DEFAULT_PROVIDERS_JSON: &str =
    include_str!(concat!(env!("OUT_DIR"), "/default_providers.json"));

pub fn parse_bundled_providers_config(raw: &str) -> Option<ProvidersConfigFile> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed: ProvidersConfigFile = serde_json::from_str(trimmed).ok()?;
    validate_providers_config(&parsed).ok()?;
    if parsed.providers.is_empty() {
        return None;
    }
    Some(parsed)
}

pub fn default_providers_config() -> ProvidersConfigFile {
    if let Some(bundled) = parse_bundled_providers_config(BUNDLED_DEFAULT_PROVIDERS_JSON) {
        return bundled;
    }

    let mut template_headers = HashMap::new();
    template_headers.insert(
        "User-Agent".to_string(),
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36".to_string(),
    );
    template_headers.insert("Accept".to_string(), "application/json".to_string());

    ProvidersConfigFile {
        version: 1,
        providers: vec![
            ProviderConfig {
                id: "public-demo".to_string(),
                name: "Public Demo HLS".to_string(),
                enabled: false,
                kind: "demo".to_string(),
                hosts: Vec::new(),
                endpoints: ProviderEndpoints::default(),
                headers: HashMap::new(),
                field_mappings: FieldMappings::default(),
                signing: None,
                auth: None,
                build_tag_prefix: None,
                build_tag_suffix: None,
            },
            ProviderConfig {
                id: "custom-json-template".to_string(),
                name: "Custom REST API (Template)".to_string(),
                enabled: false,
                kind: "json_rest".to_string(),
                hosts: vec![
                    "https://api-primary.example.com".to_string(),
                    "https://api-backup.example.com".to_string(),
                ],
                endpoints: ProviderEndpoints {
                    search: EndpointSpec::Detailed {
                        path: "/api/search".to_string(),
                        method: Some("POST".to_string()),
                        body_template: Some(r#"{"keyword":"{query}","page":1}"#.to_string()),
                        headers: None,
                        skip_signing: None,
                    },
                    details: EndpointSpec::Path("/api/detail?id={id}".to_string()),
                    seasons: None,
                    streams: EndpointSpec::Path(
                        "/api/play?id={id}&episode={episode_id}".to_string(),
                    ),
                    home: None,
                    movies: None,
                    series: None,
                    captions: None,
                },
                headers: template_headers,
                field_mappings: FieldMappings {
                    search_items: "data.items".to_string(),
                    streams: "data.streams".to_string(),
                    ..FieldMappings::default()
                },
                signing: Some(SigningConfig {
                    algorithm: "hmac-sha256".to_string(),
                    encoding: "hex".to_string(),
                    header_name: "X-Signature".to_string(),
                    timestamp_header: Some("X-Timestamp".to_string()),
                    secret_key: "replace-with-your-api-secret".to_string(),
                    secret_key_encoding: None,
                    mode: None,
                    header_format: None,
                    body_hash_max_bytes: None,
                    format: "{method}:{path}:{timestamp}:{body}".to_string(),
                }),
                auth: None,
                build_tag_prefix: None,
                build_tag_suffix: None,
            },
        ],
    }
}

pub fn validate_providers_config(config: &ProvidersConfigFile) -> Result<(), String> {
    let mut seen_ids = std::collections::HashSet::new();
    for p in &config.providers {
        let id = p.id.trim();
        if id.is_empty() {
            return Err("Every provider must have a non-empty 'id'.".to_string());
        }
        if !seen_ids.insert(id.to_ascii_lowercase()) {
            return Err(format!("Duplicate provider id '{id}'."));
        }
        if p.name.trim().is_empty() {
            return Err(format!("Provider '{id}' must have a non-empty 'name'."));
        }
        if p.enabled && p.kind.eq_ignore_ascii_case("json_rest") {
            if p.hosts.is_empty() {
                return Err(format!(
                    "Enabled json_rest provider '{id}' must define at least one host in 'hosts'."
                ));
            }
            for host in &p.hosts {
                if !host.starts_with("http://") && !host.starts_with("https://") {
                    return Err(format!(
                        "Provider '{id}' has invalid host '{host}' (must start with http:// or https://)."
                    ));
                }
            }
            if p.endpoints.search.path().trim().is_empty() {
                return Err(format!(
                    "Enabled json_rest provider '{id}' must define 'endpoints.search'."
                ));
            }
        }
        if let Some(sig) = &p.signing {
            let alg = sig.algorithm.trim().to_ascii_lowercase();
            if alg != "hmac-md5" && alg != "hmac-sha256" {
                return Err(format!(
                    "Provider '{id}' uses unsupported signing algorithm '{}' (use 'hmac-md5' or 'hmac-sha256').",
                    sig.algorithm
                ));
            }
            let enc = sig.encoding.trim().to_ascii_lowercase();
            if enc != "hex" && enc != "base64" {
                return Err(format!(
                    "Provider '{id}' uses unsupported signing encoding '{}' (use 'hex' or 'base64').",
                    sig.encoding
                ));
            }
            if sig.header_name.trim().is_empty() {
                return Err(format!(
                    "Provider '{id}' signing config requires a non-empty 'header_name'."
                ));
            }
            if let Some(mode) = sig.mode.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let lower = mode.to_ascii_lowercase();
                if lower != "template" && lower != "canonical_v2" {
                    return Err(format!(
                        "Provider '{id}' signing config uses unsupported mode '{mode}' (use 'template' or 'canonical_v2')."
                    ));
                }
            }
            if let Some(key_enc) = sig
                .secret_key_encoding
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let lower = key_enc.to_ascii_lowercase();
                if lower != "utf8" && lower != "base64" {
                    return Err(format!(
                        "Provider '{id}' signing config uses unsupported secret_key_encoding '{key_enc}' (use 'utf8' or 'base64')."
                    ));
                }
            }
        }
        if let Some(auth) = &p.auth {
            if auth.path.trim().is_empty() {
                return Err(format!(
                    "Provider '{id}' auth config requires a non-empty 'path'."
                ));
            }
            if auth.token_json_path.trim().is_empty() {
                return Err(format!(
                    "Provider '{id}' auth config requires a non-empty 'token_json_path'."
                ));
            }
            if auth.inject_header.trim().is_empty() {
                return Err(format!(
                    "Provider '{id}' auth config requires a non-empty 'inject_header'."
                ));
            }
            if let Some(method) = auth.method.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if !method.eq_ignore_ascii_case("GET") && !method.eq_ignore_ascii_case("POST") {
                    return Err(format!(
                        "Provider '{id}' auth config uses unsupported method '{method}' (use 'GET' or 'POST')."
                    ));
                }
            }
        }
    }
    Ok(())
}
