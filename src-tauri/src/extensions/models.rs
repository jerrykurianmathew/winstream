use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;

fn deserialize_id_to_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    match val {
        serde_json::Value::String(s) => Ok(s.trim().to_string()),
        serde_json::Value::Number(n) => Ok(n.to_string()),
        _ => Err(serde::de::Error::custom("extension id must be string or number")),
    }
}

pub const EXT_KIND_MANGAYOMI: &str = "mangayomi";
pub const EXT_KIND_NUVIO: &str = "nuvio";

fn default_true() -> bool {
    true
}

fn default_ext_kind() -> String {
    EXT_KIND_MANGAYOMI.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtRepo {
    pub url: String,
    pub name: String,
    pub added_at: i64,
    #[serde(default)]
    pub last_fetched_at: Option<i64>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub extension_count: usize,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtManifest {
    #[serde(deserialize_with = "deserialize_id_to_string")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub icon_url: String,
    #[serde(default)]
    pub source_code_url: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub is_nsfw: bool,
    #[serde(default)]
    pub has_cloudflare: bool,
    #[serde(default)]
    pub source_code_language: Option<i64>,
    #[serde(default)]
    pub is_manga: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtCatalogEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub lang: String,
    pub icon_url: String,
    pub source_code_url: String,
    pub base_url: String,
    pub is_nsfw: bool,
    pub has_cloudflare: bool,
    pub repo_url: String,
    pub installed: bool,
    pub installed_version: Option<String>,
    pub update_available: bool,
    #[serde(default = "default_ext_kind")]
    pub kind: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub supported_types: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtInstalledEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub lang: String,
    pub icon_url: String,
    pub source_code_url: String,
    pub base_url: String,
    pub is_nsfw: bool,
    pub has_cloudflare: bool,
    pub repo_url: String,
    pub installed_at: i64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub has_backup: bool,
    #[serde(default = "default_ext_kind")]
    pub kind: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub supported_types: Vec<String>,
}

impl ExtInstalledEntry {
    pub fn is_nuvio(&self) -> bool {
        self.kind.eq_ignore_ascii_case(EXT_KIND_NUVIO)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtRepoTestResult {
    pub ok: bool,
    pub url: String,
    pub extension_count: usize,
    pub latency_ms: u64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExtNetworkOverrides {
    #[serde(default)]
    pub cookie: String,
    #[serde(default)]
    pub user_agent: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtDomainOverrides {
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub domains: HashMap<String, String>,
    #[serde(default)]
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NuvioPluginHealthEntry {
    pub id: String,
    pub successes: u32,
    pub consecutive_failures: u32,
    pub attempts: u32,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NuvioPluginTestResult {
    pub id: String,
    pub name: String,
    pub status: String,
    pub playable_count: usize,
    pub blocked_count: usize,
    pub latency_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtSearchItem {
    pub name: String,
    pub url: String,
    pub poster_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtSearchPage {
    pub items: Vec<ExtSearchItem>,
    pub has_next_page: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtEpisode {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtDetail {
    pub name: String,
    pub poster_url: String,
    pub description: String,
    pub genres: Vec<String>,
    pub status: Option<i64>,
    pub url: String,
    pub episodes: Vec<ExtEpisode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtSubtitle {
    pub url: String,
    pub label: String,
    pub lang: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtVideoSource {
    pub url: String,
    pub quality: String,
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub subtitles: Vec<ExtSubtitle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtPrefEntry {
    pub key: String,
    /// "switch" | "list" | "multiSelect" | "text"
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub value: serde_json::Value,
    #[serde(default)]
    pub entries: Vec<String>,
    #[serde(default)]
    pub entry_values: Vec<String>,
}

pub fn sanitize_ext_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 80 {
        return Err("Invalid extension id".to_string());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("Extension id contains invalid characters".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn build_nuvio_ext_id(raw_id: &str) -> Result<String, String> {
    let mut slug = String::with_capacity(raw_id.len());
    let mut last_dash = false;
    for ch in raw_id.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() || lower == '_' {
            slug.push(lower);
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let clean = slug.trim_matches(['-', '_']);
    if clean.is_empty() {
        return Err("Invalid Nuvio scraper id".to_string());
    }
    let prefixed = if clean.starts_with("nuvio-") {
        clean.to_string()
    } else {
        format!("nuvio-{clean}")
    };
    let truncated: String = prefixed.chars().take(80).collect();
    let final_id = truncated.trim_end_matches('-');
    sanitize_ext_id(final_id)
}
