use crate::diagnostics::{compare_semver, log_info};
use crate::extensions::models::{
    build_nuvio_ext_id, sanitize_ext_id, ExtCatalogEntry, ExtDetail, ExtDomainOverrides,
    ExtInstalledEntry, ExtManifest, ExtNetworkOverrides, ExtPrefEntry, ExtRepo, ExtRepoTestResult,
    ExtSearchPage, ExtVideoSource, NuvioPluginHealthEntry, EXT_KIND_MANGAYOMI, EXT_KIND_NUVIO,
};
use crate::extensions::runtime::{
    build_extension_http_client, count_non_http_nuvio_entries, load_prefs_public,
    normalize_detail, normalize_nuvio_streams, normalize_preferences, normalize_search_page,
    normalize_video_list, parse_domain_overrides_input, run_extension_call,
    run_nuvio_get_streams_with_telemetry, save_prefs_public, ExtHttpTelemetry,
};
use crate::repo::validate_public_http_url;
use reqwest::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_SCRIPT_BYTES: usize = 5 * 1024 * 1024;
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(120);
const DETAIL_CACHE_TTL: Duration = Duration::from_secs(300);
const VIDEO_CACHE_TTL: Duration = Duration::from_secs(120);
const NUVIO_STREAM_CACHE_TTL: Duration = Duration::from_secs(120);
const DEAD_STREAM_HOST_TTL: Duration = Duration::from_secs(300);
const MAX_DEAD_HOST_ENTRIES: usize = 256;
const NUVIO_HEALTH_DECAY_MS: i64 = 7 * 24 * 3600 * 1000;
const MAX_CACHE_ENTRIES: usize = 128;

#[derive(Debug, Clone)]
pub(crate) struct ParsedRepoEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub lang: String,
    pub icon_url: String,
    pub source_code_url: String,
    pub base_url: String,
    pub is_nsfw: bool,
    pub has_cloudflare: bool,
    pub kind: String,
    pub description: String,
    pub supported_types: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedRepoManifest {
    pub repo_name: Option<String>,
    pub entries: Vec<ParsedRepoEntry>,
}

fn resolve_repo_relative_url(base_url: Option<&reqwest::Url>, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return validate_public_http_url(trimmed, "nuvio url").ok();
    }
    let resolved = base_url?.join(trimmed).ok()?.to_string();
    validate_public_http_url(&resolved, "nuvio url").ok()
}

fn format_nuvio_languages(val: Option<&Value>) -> String {
    let mut langs: Vec<String> = Vec::new();
    match val {
        Some(Value::Array(arr)) => {
            for item in arr {
                if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let lower = s.to_ascii_lowercase();
                    if !langs.contains(&lower) {
                        langs.push(lower);
                    }
                }
                if langs.len() >= 2 {
                    break;
                }
            }
        }
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                langs.push(trimmed.to_ascii_lowercase());
            }
        }
        _ => {}
    }
    if langs.is_empty() {
        "all".to_string()
    } else {
        langs.join("/")
    }
}

pub(crate) fn parse_repo_manifest_json(
    repo_url: &str,
    text: &str,
) -> Result<ParsedRepoManifest, String> {
    let val: Value = serde_json::from_str(text)
        .map_err(|e| format!("Invalid extension repository JSON: {e}"))?;

    match val {
        Value::Array(_) => {
            let manifests: Vec<ExtManifest> = serde_json::from_value(val)
                .map_err(|e| format!("Invalid anime_index.json manifest: {e}"))?;
            let mut entries = Vec::new();
            for m in manifests {
                let is_js = m.source_code_language.unwrap_or(1) == 1
                    || m.source_code_url.to_ascii_lowercase().ends_with(".js");
                if m.is_manga || !is_js || m.source_code_url.trim().is_empty() {
                    continue;
                }
                let Ok(safe_id) = sanitize_ext_id(&m.id) else {
                    continue;
                };
                entries.push(ParsedRepoEntry {
                    id: safe_id,
                    name: m.name,
                    version: m.version,
                    lang: if m.lang.is_empty() {
                        "all".to_string()
                    } else {
                        m.lang
                    },
                    icon_url: m.icon_url,
                    source_code_url: m.source_code_url,
                    base_url: m.base_url,
                    is_nsfw: m.is_nsfw,
                    has_cloudflare: m.has_cloudflare,
                    kind: EXT_KIND_MANGAYOMI.to_string(),
                    description: String::new(),
                    supported_types: Vec::new(),
                });
            }
            Ok(ParsedRepoManifest {
                repo_name: None,
                entries,
            })
        }
        Value::Object(ref obj) => {
            if let Some(scrapers) = obj.get("scrapers").and_then(Value::as_array) {
                let repo_name = obj
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                let base_url = reqwest::Url::parse(repo_url).ok();
                let mut entries = Vec::new();
                for scraper in scrapers {
                    let Some(s_obj) = scraper.as_object() else {
                        continue;
                    };
                    let raw_id = match s_obj.get("id") {
                        Some(Value::String(s)) => s.trim().to_string(),
                        Some(Value::Number(n)) => n.to_string(),
                        _ => String::new(),
                    };
                    let Ok(safe_id) = build_nuvio_ext_id(&raw_id) else {
                        continue;
                    };
                    let raw_path = s_obj
                        .get("filename")
                        .or_else(|| s_obj.get("sourceCodeUrl"))
                        .or_else(|| s_obj.get("url"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let Some(script_url) = resolve_repo_relative_url(base_url.as_ref(), raw_path)
                    else {
                        continue;
                    };
                    let name = s_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&raw_id)
                        .to_string();
                    let version = s_obj
                        .get("version")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("1.0.0")
                        .to_string();
                    let description = s_obj
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("")
                        .chars()
                        .take(240)
                        .collect();
                    let raw_logo = s_obj
                        .get("logo")
                        .or_else(|| s_obj.get("iconUrl"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let icon_url =
                        resolve_repo_relative_url(base_url.as_ref(), raw_logo).unwrap_or_default();
                    let lang = format_nuvio_languages(s_obj.get("contentLanguage"));
                    let supported_types: Vec<String> = s_obj
                        .get("supportedTypes")
                        .or_else(|| s_obj.get("types"))
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(|s| s.trim().to_ascii_lowercase())
                                .filter(|s| !s.is_empty())
                                .take(6)
                                .collect()
                        })
                        .unwrap_or_default();
                    let is_nsfw = s_obj
                        .get("isNsfw")
                        .or_else(|| s_obj.get("nsfw"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);

                    entries.push(ParsedRepoEntry {
                        id: safe_id,
                        name,
                        version,
                        lang,
                        icon_url,
                        source_code_url: script_url,
                        base_url: String::new(),
                        is_nsfw,
                        has_cloudflare: false,
                        kind: EXT_KIND_NUVIO.to_string(),
                        description,
                        supported_types,
                    });
                }
                if entries.is_empty() {
                    return Err("Nuvio manifest contains no valid JavaScript scrapers".to_string());
                }
                return Ok(ParsedRepoManifest { repo_name, entries });
            }

            if obj.contains_key("pluginLists") || obj.contains_key("manifestVersion") {
                return Err("This is a CloudStream Android repository (.cs3/.dex bytecode), which cannot run in WinStream's JS extension sandbox. Use Mangayomi (anime_index.json) or Nuvio (manifest.json) JS repositories here.".to_string());
            }
            if obj.contains_key("resources") || obj.contains_key("catalogs") {
                return Err("This is a Stremio addon manifest. Add it in Plugins / Repos -> Add Repository instead.".to_string());
            }
            Err("Invalid extension repository manifest (expected Mangayomi anime_index.json array or Nuvio manifest.json with scrapers)".to_string())
        }
        _ => Err("Invalid extension repository manifest (expected Mangayomi anime_index.json array or Nuvio manifest.json with scrapers)".to_string()),
    }
}

fn parse_numeric_semver(v: &str) -> Option<(u64, u64, u64)> {
    let stripped = v.trim().trim_start_matches(['v', 'V']);
    let core = stripped.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub(crate) fn is_catalog_update_available(
    installed_version: &str,
    catalog_version: &str,
    same_repo: bool,
) -> bool {
    if compare_semver(installed_version, catalog_version) {
        return true;
    }
    if parse_numeric_semver(installed_version).is_some()
        && parse_numeric_semver(catalog_version).is_some()
    {
        return false;
    }
    same_repo && !catalog_version.trim().is_empty() && installed_version.trim() != catalog_version.trim()
}

pub struct NuvioStreamsOutcome {
    pub streams: Vec<ExtVideoSource>,
    pub non_http_count: usize,
    pub telemetry: ExtHttpTelemetry,
}

#[derive(Debug, Clone, Default)]
pub struct NuvioPluginHealth {
    pub successes: u32,
    pub consecutive_failures: u32,
    pub attempts: u32,
    pub last_status: Option<String>,
    pub updated_at: i64,
}

pub struct ExtensionManager {
    base_dir: PathBuf,
    repos_file: PathBuf,
    installed_file: PathBuf,
    catalog_cache_file: PathBuf,
    domain_overrides_file: PathBuf,
    scripts_dir: PathBuf,
    prefs_dir: PathBuf,
    cookies_dir: PathBuf,
    http: Client,
    probe_http: Client,
    ext_clients: Mutex<HashMap<String, Client>>,
    catalog_cache: Mutex<Vec<ExtCatalogEntry>>,
    search_cache: Mutex<HashMap<String, (Instant, ExtSearchPage)>>,
    detail_cache: Mutex<HashMap<String, (Instant, ExtDetail)>>,
    video_cache: Mutex<HashMap<String, (Instant, Vec<ExtVideoSource>)>>,
    nuvio_stream_cache: Mutex<HashMap<String, (Instant, Vec<ExtVideoSource>)>>,
    nuvio_health: Mutex<HashMap<String, NuvioPluginHealth>>,
    dead_stream_hosts: Mutex<HashMap<String, Instant>>,
    domain_overrides: Mutex<ExtDomainOverrides>,
    db: Mutex<Option<crate::storage::Database>>,
}

impl ExtensionManager {
    pub fn new(app_data_dir: &Path) -> Result<Self, String> {
        let base_dir = app_data_dir.join("extensions");
        let scripts_dir = base_dir.join("scripts");
        let prefs_dir = base_dir.join("prefs");
        let cookies_dir = base_dir.join("cookies");
        fs::create_dir_all(&scripts_dir)
            .map_err(|e| format!("Failed creating extensions/scripts dir: {e}"))?;
        fs::create_dir_all(&prefs_dir)
            .map_err(|e| format!("Failed creating extensions/prefs dir: {e}"))?;
        fs::create_dir_all(&cookies_dir)
            .map_err(|e| format!("Failed creating extensions/cookies dir: {e}"))?;

        let http = Client::builder()
            .timeout(Duration::from_secs(12))
            .connect_timeout(Duration::from_secs(7))
            .redirect(crate::providers::native::public_redirect_policy(5))
            .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
            .user_agent("WinStream/0.3")
            .build()
            .map_err(|e| format!("Failed initializing extension manager HTTP client: {e}"))?;

        let probe_http = Client::builder()
            .timeout(Duration::from_secs(4))
            .connect_timeout(Duration::from_secs(3))
            .redirect(crate::providers::native::public_redirect_policy(4))
            .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .build()
            .map_err(|e| format!("Failed initializing extension stream probe client: {e}"))?;

        let catalog_cache_file = base_dir.join("catalog_cache.json");
        let disk_cache = fs::read_to_string(&catalog_cache_file)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<ExtCatalogEntry>>(&raw).ok())
            .unwrap_or_default();

        let domain_overrides_file = base_dir.join("domain_overrides.json");
        let disk_overrides = fs::read_to_string(&domain_overrides_file)
            .ok()
            .and_then(|raw| serde_json::from_str::<ExtDomainOverrides>(&raw).ok())
            .unwrap_or_default();

        Ok(Self {
            repos_file: base_dir.join("repos.json"),
            installed_file: base_dir.join("installed.json"),
            catalog_cache_file,
            domain_overrides_file,
            base_dir,
            scripts_dir,
            prefs_dir,
            cookies_dir,
            http,
            probe_http,
            ext_clients: Mutex::new(HashMap::new()),
            catalog_cache: Mutex::new(disk_cache),
            search_cache: Mutex::new(HashMap::new()),
            detail_cache: Mutex::new(HashMap::new()),
            video_cache: Mutex::new(HashMap::new()),
            nuvio_stream_cache: Mutex::new(HashMap::new()),
            nuvio_health: Mutex::new(HashMap::new()),
            dead_stream_hosts: Mutex::new(HashMap::new()),
            domain_overrides: Mutex::new(disk_overrides),
            db: Mutex::new(None),
        })
    }

    pub fn attach_database(&self, db: crate::storage::Database) {
        let now_ms = chrono::Utc::now().timestamp_millis();
        if let Ok(rows) = db.load_nuvio_plugin_health() {
            if let Ok(mut guard) = self.nuvio_health.lock() {
                for (id, row) in rows {
                    let decayed_failures = if now_ms.saturating_sub(row.updated_at) > NUVIO_HEALTH_DECAY_MS {
                        0
                    } else {
                        row.consecutive_failures
                    };
                    guard.insert(
                        id,
                        NuvioPluginHealth {
                            successes: row.successes,
                            consecutive_failures: decayed_failures,
                            attempts: row.attempts,
                            last_status: row.last_status,
                            updated_at: row.updated_at,
                        },
                    );
                }
            }
        }
        if let Ok(mut g) = self.db.lock() {
            *g = Some(db);
        }
    }

    fn db_handle(&self) -> Option<crate::storage::Database> {
        self.db.lock().ok().and_then(|g| g.clone())
    }

    fn invalidate_runtime_caches(&self, safe_id: &str) {
        let prefix = format!("{safe_id}:");
        if let Ok(mut sc) = self.search_cache.lock() {
            sc.retain(|k, _| !k.starts_with(&prefix));
        }
        if let Ok(mut dc) = self.detail_cache.lock() {
            dc.retain(|k, _| !k.starts_with(&prefix));
        }
        if let Ok(mut vc) = self.video_cache.lock() {
            vc.retain(|k, _| !k.starts_with(&prefix));
        }
        if let Ok(mut nc) = self.nuvio_stream_cache.lock() {
            nc.retain(|k, _| !k.starts_with(&prefix));
        }
        if let Ok(mut nh) = self.nuvio_health.lock() {
            nh.remove(safe_id);
        }
        if let Some(db) = self.db_handle() {
            let _ = db.delete_nuvio_plugin_health(safe_id);
        }
    }

    pub fn clear_all_runtime_caches(&self) {
        if let Ok(mut sc) = self.search_cache.lock() {
            sc.clear();
        }
        if let Ok(mut dc) = self.detail_cache.lock() {
            dc.clear();
        }
        if let Ok(mut vc) = self.video_cache.lock() {
            vc.clear();
        }
        if let Ok(mut nc) = self.nuvio_stream_cache.lock() {
            nc.clear();
        }
        if let Ok(mut dh) = self.dead_stream_hosts.lock() {
            dh.clear();
        }
    }

    pub fn get_nuvio_health_snapshot(&self) -> HashMap<String, NuvioPluginHealth> {
        self.nuvio_health
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn list_nuvio_health_entries(&self) -> Vec<NuvioPluginHealthEntry> {
        let Ok(guard) = self.nuvio_health.lock() else {
            return Vec::new();
        };
        guard
            .iter()
            .map(|(id, h)| NuvioPluginHealthEntry {
                id: id.clone(),
                successes: h.successes,
                consecutive_failures: h.consecutive_failures,
                attempts: h.attempts,
                last_status: h.last_status.clone(),
                updated_at: h.updated_at,
            })
            .collect()
    }

    pub fn reset_all_nuvio_health(&self) {
        if let Ok(mut guard) = self.nuvio_health.lock() {
            guard.clear();
        }
        if let Ok(mut hosts) = self.dead_stream_hosts.lock() {
            hosts.clear();
        }
        if let Ok(mut cache) = self.nuvio_stream_cache.lock() {
            cache.clear();
        }
        if let Some(db) = self.db_handle() {
            let _ = db.clear_all_nuvio_plugin_health();
        }
    }

    pub fn record_nuvio_outcome_with_status(
        &self,
        extension_id: &str,
        stream_count: usize,
        failed: bool,
        status_label: Option<&str>,
    ) {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let persisted = if let Ok(mut guard) = self.nuvio_health.lock() {
            let entry = guard.entry(extension_id.to_string()).or_default();
            entry.attempts = entry.attempts.saturating_add(1);
            if stream_count > 0 {
                entry.successes = entry.successes.saturating_add(1);
                entry.consecutive_failures = 0;
            } else if failed {
                entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
            }
            if let Some(st) = status_label.map(str::trim).filter(|s| !s.is_empty()) {
                entry.last_status = Some(st.to_string());
            }
            entry.updated_at = now_ms;
            Some(entry.clone())
        } else {
            None
        };
        if let (Some(db), Some(h)) = (self.db_handle(), persisted) {
            let _ = db.upsert_nuvio_plugin_health(
                extension_id,
                h.successes,
                h.consecutive_failures,
                h.attempts,
                h.last_status.as_deref(),
            );
        }
    }

    pub fn probe_http_client(&self) -> Client {
        self.probe_http.clone()
    }

    pub fn is_stream_host_blocked(&self, host_key: &str) -> bool {
        let Ok(guard) = self.dead_stream_hosts.lock() else {
            return false;
        };
        guard
            .get(host_key)
            .is_some_and(|at| at.elapsed() < DEAD_STREAM_HOST_TTL)
    }

    pub fn mark_stream_host_blocked(&self, host_key: &str) {
        let Ok(mut guard) = self.dead_stream_hosts.lock() else {
            return;
        };
        if guard.len() >= MAX_DEAD_HOST_ENTRIES && !guard.contains_key(host_key) {
            guard.retain(|_, at| at.elapsed() < DEAD_STREAM_HOST_TTL);
            if guard.len() >= MAX_DEAD_HOST_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(host_key.to_string(), Instant::now());
    }

    pub fn demote_nuvio_plugin_by_name(&self, plugin_name: &str) {
        let needle = plugin_name.trim();
        if needle.is_empty() {
            return;
        }
        let matching_ids: Vec<String> = self
            .list_installed()
            .into_iter()
            .filter(|e| e.is_nuvio() && e.name.trim().eq_ignore_ascii_case(needle))
            .map(|e| e.id)
            .collect();
        if matching_ids.is_empty() {
            return;
        }
        let now_ms = chrono::Utc::now().timestamp_millis();
        let updates: Vec<(String, NuvioPluginHealth)> = if let Ok(mut guard) = self.nuvio_health.lock() {
            matching_ids
                .into_iter()
                .map(|id| {
                    let entry = guard.entry(id.clone()).or_default();
                    entry.attempts = entry.attempts.saturating_add(1);
                    entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
                    entry.last_status = Some("blocked".to_string());
                    entry.updated_at = now_ms;
                    (id, entry.clone())
                })
                .collect()
        } else {
            Vec::new()
        };
        if let Some(db) = self.db_handle() {
            for (id, h) in updates {
                let _ = db.upsert_nuvio_plugin_health(
                    &id,
                    h.successes,
                    h.consecutive_failures,
                    h.attempts,
                    h.last_status.as_deref(),
                );
            }
        }
    }

    pub fn clear_nuvio_stream_cache(&self) {
        if let Ok(mut guard) = self.nuvio_stream_cache.lock() {
            guard.clear();
        }
    }

    pub fn clear_dead_stream_hosts(&self) {
        if let Ok(mut guard) = self.dead_stream_hosts.lock() {
            guard.clear();
        }
    }

    pub fn has_enabled_nuvio(&self) -> bool {
        self.list_installed()
            .iter()
            .any(|e| e.enabled && e.is_nuvio())
    }

    fn write_bytes_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let tmp_name = format!(
            "{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
        );
        let tmp = path.with_file_name(tmp_name);
        if fs::write(&tmp, bytes).is_ok() {
            if fs::rename(&tmp, path).is_ok() {
                return Ok(());
            }
            let _ = fs::remove_file(&tmp);
        }
        fs::write(path, bytes).map_err(|e| format!("Failed writing {}: {e}", path.display()))
    }

    fn write_json_atomic<T: serde::Serialize>(&self, path: &Path, value: &T) -> Result<(), String> {
        let json = serde_json::to_string_pretty(value)
            .map_err(|e| format!("Failed serializing {}: {e}", path.display()))?;
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, json.as_bytes()).is_ok() {
            if fs::rename(&tmp, path).is_ok() {
                return Ok(());
            }
            let _ = fs::remove_file(&tmp);
        }
        fs::write(path, json.as_bytes())
            .map_err(|e| format!("Failed writing {}: {e}", path.display()))
    }

    pub fn list_repos(&self) -> Vec<ExtRepo> {
        fs::read_to_string(&self.repos_file)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<ExtRepo>>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn list_installed(&self) -> Vec<ExtInstalledEntry> {
        fs::read_to_string(&self.installed_file)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<ExtInstalledEntry>>(&raw).ok())
            .unwrap_or_default()
    }

    fn derive_repo_name(url: &str) -> String {
        if let Ok(parsed) = reqwest::Url::parse(url) {
            let segs: Vec<&str> = parsed
                .path_segments()
                .map(|s| s.filter(|p| !p.is_empty()).collect())
                .unwrap_or_default();
            if segs.len() >= 2 {
                return format!("{}/{}", segs[0], segs[1]);
            }
            if let Some(host) = parsed.host_str() {
                return host.to_string();
            }
        }
        "Extension Repository".to_string()
    }

    async fn fetch_repo_manifests(&self, url: &str) -> Result<ParsedRepoManifest, String> {
        let valid_url = validate_public_http_url(url, "repository url")?;
        let resp = self
            .http
            .get(&valid_url)
            .send()
            .await
            .map_err(|e| format!("Failed fetching repo {valid_url}: {e}"))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("Repository returned HTTP {}", status.as_u16()));
        }
        let text = resp
            .text()
            .await
            .map_err(|e| format!("Failed reading repo manifest: {e}"))?;
        parse_repo_manifest_json(&valid_url, &text)
    }

    pub async fn add_repo(&self, url: String) -> Result<ExtRepo, String> {
        let valid_url = validate_public_http_url(url.trim(), "repository url")?;
        let parsed = self.fetch_repo_manifests(&valid_url).await?;
        let _ = self.base_dir.exists();
        let mut repos = self.list_repos();
        let repo = ExtRepo {
            name: parsed
                .repo_name
                .unwrap_or_else(|| Self::derive_repo_name(&valid_url)),
            url: valid_url.clone(),
            added_at: chrono::Utc::now().timestamp_millis(),
            last_fetched_at: Some(chrono::Utc::now().timestamp_millis()),
            last_error: None,
            extension_count: parsed.entries.len(),
            enabled: true,
        };
        repos.retain(|r| r.url != valid_url);
        repos.push(repo.clone());
        self.write_json_atomic(&self.repos_file, &repos)?;
        log_info(
            "ext",
            format!(
                "Added extension repo '{}' ({} entries)",
                repo.name, repo.extension_count
            ),
        );
        Ok(repo)
    }

    pub async fn test_repo(&self, url: String) -> Result<ExtRepoTestResult, String> {
        let started = Instant::now();
        let clean = url.trim().to_string();
        match self.fetch_repo_manifests(&clean).await {
            Ok(parsed) => Ok(ExtRepoTestResult {
                ok: true,
                url: clean,
                extension_count: parsed.entries.len(),
                latency_ms: started.elapsed().as_millis() as u64,
                message: format!("Reachable — {} entries found", parsed.entries.len()),
            }),
            Err(err) => Ok(ExtRepoTestResult {
                ok: false,
                url: clean,
                extension_count: 0,
                latency_ms: started.elapsed().as_millis() as u64,
                message: err,
            }),
        }
    }

    pub fn toggle_repo(&self, url: String, enabled: bool) -> Result<ExtRepo, String> {
        let clean = url.trim();
        let mut repos = self.list_repos();
        let idx = repos
            .iter()
            .position(|r| r.url.trim().eq_ignore_ascii_case(clean))
            .ok_or_else(|| format!("Extension repository not found: {clean}"))?;
        repos[idx].enabled = enabled;
        if enabled {
            repos[idx].last_error = None;
        }
        let updated = repos[idx].clone();
        self.write_json_atomic(&self.repos_file, &repos)?;
        if !enabled {
            let repo_url = updated.url.clone();
            if let Ok(mut cache) = self.catalog_cache.lock() {
                cache.retain(|entry| !entry.repo_url.trim().eq_ignore_ascii_case(repo_url.trim()));
                let _ = self.write_json_atomic(&self.catalog_cache_file, &*cache);
            }
        }
        Ok(updated)
    }

    pub fn remove_repo(&self, url: String) -> Result<(), String> {
        let clean = url.trim();
        let mut repos = self.list_repos();
        repos.retain(|r| r.url != clean);
        self.write_json_atomic(&self.repos_file, &repos)?;
        if let Ok(mut cache) = self.catalog_cache.lock() {
            cache.retain(|entry| entry.repo_url != clean);
            let _ = self.write_json_atomic(&self.catalog_cache_file, &*cache);
        }
        Ok(())
    }

    pub(crate) fn merge_catalog_slots_deterministic(
        repos: &mut [ExtRepo],
        slot_results: Vec<Option<Result<ParsedRepoManifest, String>>>,
        installed_map: &HashMap<String, ExtInstalledEntry>,
        now_ms: i64,
    ) -> (HashMap<String, ExtCatalogEntry>, Vec<String>) {
        let mut merged: HashMap<String, ExtCatalogEntry> = HashMap::new();
        let mut errors: Vec<String> = Vec::new();
        // Merge strictly in repo list order so earlier repos deterministically win ID collisions.
        for (idx, maybe_res) in slot_results.into_iter().enumerate() {
            let Some(res) = maybe_res else {
                continue;
            };
            let repo_url = repos[idx].url.clone();
            let repo_name = repos[idx].name.clone();
            match res {
                Ok(parsed) => {
                    repos[idx].last_fetched_at = Some(now_ms);
                    repos[idx].last_error = None;
                    repos[idx].extension_count = parsed.entries.len();
                    if let Some(rn) = parsed.repo_name {
                        repos[idx].name = rn;
                    }
                    for m in parsed.entries {
                        let installed_entry = installed_map.get(&m.id);
                        let same_repo =
                            installed_entry.is_some_and(|inst| inst.repo_url == repo_url);
                        let update_available = installed_entry.is_some_and(|inst| {
                            is_catalog_update_available(&inst.version, &m.version, same_repo)
                        });
                        merged.entry(m.id.clone()).or_insert(ExtCatalogEntry {
                            id: m.id,
                            name: m.name,
                            version: m.version,
                            lang: m.lang,
                            icon_url: m.icon_url,
                            source_code_url: m.source_code_url,
                            base_url: m.base_url,
                            is_nsfw: m.is_nsfw,
                            has_cloudflare: m.has_cloudflare,
                            repo_url: repo_url.clone(),
                            installed: installed_entry.is_some(),
                            installed_version: installed_entry.map(|i| i.version.clone()),
                            update_available,
                            kind: m.kind,
                            description: m.description,
                            supported_types: m.supported_types,
                        });
                    }
                }
                Err(err) => {
                    repos[idx].last_fetched_at = Some(now_ms);
                    repos[idx].last_error = Some(err.clone());
                    errors.push(format!("{repo_name}: {err}"));
                }
            }
        }
        (merged, errors)
    }

    pub async fn fetch_catalog(&self) -> Result<Vec<ExtCatalogEntry>, String> {
        let mut repos = self.list_repos();
        if repos.is_empty() || !repos.iter().any(|r| r.enabled) {
            if let Ok(mut cache) = self.catalog_cache.lock() {
                cache.clear();
                let _ = self.write_json_atomic(&self.catalog_cache_file, &*cache);
            }
            return Ok(Vec::new());
        }
        let installed_map: HashMap<String, ExtInstalledEntry> = self
            .list_installed()
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect();

        // Fetch only enabled repositories concurrently
        let mut join_set = tokio::task::JoinSet::new();
        for (idx, repo) in repos.iter().enumerate() {
            if !repo.enabled {
                continue;
            }
            let http = self.http.clone();
            let repo_url = repo.url.clone();
            join_set.spawn(async move {
                let res = async {
                    let valid_url = validate_public_http_url(&repo_url, "repository url")?;
                    let resp = http
                        .get(&valid_url)
                        .send()
                        .await
                        .map_err(|e| format!("Failed fetching repo {valid_url}: {e}"))?;
                    let status = resp.status();
                    if !status.is_success() {
                        return Err(format!("Repository returned HTTP {}", status.as_u16()));
                    }
                    let text = resp
                        .text()
                        .await
                        .map_err(|e| format!("Failed reading repo manifest: {e}"))?;
                    parse_repo_manifest_json(&valid_url, &text)
                }
                .await;
                (idx, res)
            });
        }

        let mut slot_results: Vec<Option<Result<ParsedRepoManifest, String>>> =
            (0..repos.len()).map(|_| None).collect();
        let now_ms = chrono::Utc::now().timestamp_millis();

        while let Some(joined) = join_set.join_next().await {
            let Ok((idx, res)) = joined else {
                continue;
            };
            if let Some(slot) = slot_results.get_mut(idx) {
                *slot = Some(res);
            }
        }

        let (merged, errors) =
            Self::merge_catalog_slots_deterministic(&mut repos, slot_results, &installed_map, now_ms);
        let _ = self.write_json_atomic(&self.repos_file, &repos);

        if merged.is_empty() && !errors.is_empty() {
            // Serve disk cache when offline so the UI stays usable
            if let Ok(cache) = self.catalog_cache.lock() {
                if !cache.is_empty() {
                    return Ok(cache.clone());
                }
            }
            return Err(errors.join(" | "));
        }

        let mut list: Vec<ExtCatalogEntry> = merged.into_values().collect();
        list.sort_by_key(|a| a.name.to_lowercase());
        if let Ok(mut cache) = self.catalog_cache.lock() {
            *cache = list.clone();
        }
        let _ = self.write_json_atomic(&self.catalog_cache_file, &list);
        Ok(list)
    }

    pub async fn install(&self, extension_id: String) -> Result<ExtInstalledEntry, String> {
        let safe_id = sanitize_ext_id(&extension_id)?;
        let cached = self
            .catalog_cache
            .lock()
            .ok()
            .and_then(|c| c.iter().find(|e| e.id == safe_id).cloned());
        let target = match cached {
            Some(entry) => entry,
            None => self
                .fetch_catalog()
                .await?
                .into_iter()
                .find(|e| e.id == safe_id)
                .ok_or_else(|| format!("Extension '{safe_id}' not found in added repositories"))?,
        };

        let script_url = validate_public_http_url(&target.source_code_url, "extension script url")?;
        let resp = self
            .http
            .get(&script_url)
            .send()
            .await
            .map_err(|e| format!("Failed downloading extension script: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!(
                "Extension script download failed (HTTP {})",
                resp.status().as_u16()
            ));
        }
        let script_bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed reading extension script bytes: {e}"))?;
        if script_bytes.len() > MAX_SCRIPT_BYTES {
            return Err("Extension script exceeds 5 MB limit".to_string());
        }
        let script_text = std::str::from_utf8(&script_bytes)
            .map_err(|_| "Extension script is not valid UTF-8".to_string())?;

        let script_path = self.scripts_dir.join(format!("{safe_id}.js"));
        let backup_path = self.scripts_dir.join(format!("{safe_id}.js.bak"));
        let mut has_backup = backup_path.exists();
        if script_path.exists() && fs::copy(&script_path, &backup_path).is_ok() {
            has_backup = true;
        }
        self.write_bytes_atomic(&script_path, script_text.as_bytes())?;
        let sha256_hex = hex::encode(Sha256::digest(script_text.as_bytes()));

        let prev_enabled = self
            .list_installed()
            .into_iter()
            .find(|e| e.id == safe_id)
            .map(|e| e.enabled)
            .unwrap_or(true);

        let installed = ExtInstalledEntry {
            id: safe_id.clone(),
            name: target.name,
            version: target.version,
            lang: target.lang,
            icon_url: target.icon_url,
            source_code_url: target.source_code_url,
            base_url: target.base_url,
            is_nsfw: target.is_nsfw,
            has_cloudflare: target.has_cloudflare,
            repo_url: target.repo_url,
            installed_at: chrono::Utc::now().timestamp_millis(),
            enabled: prev_enabled,
            sha256: Some(sha256_hex),
            has_backup,
            kind: target.kind,
            description: target.description,
            supported_types: target.supported_types,
        };

        let mut list = self.list_installed();
        list.retain(|e| e.id != safe_id);
        list.push(installed.clone());
        list.sort_by_key(|a| a.name.to_lowercase());
        self.write_json_atomic(&self.installed_file, &list)?;
        self.invalidate_runtime_caches(&safe_id);

        if let Ok(mut cache) = self.catalog_cache.lock() {
            for item in cache.iter_mut() {
                if item.id == safe_id {
                    item.installed = true;
                    item.installed_version = Some(installed.version.clone());
                    item.update_available = false;
                }
            }
            let _ = self.write_json_atomic(&self.catalog_cache_file, &*cache);
        }

        log_info(
            "ext",
            format!("Installed extension '{}' v{} ({safe_id})", installed.name, installed.version),
        );
        Ok(installed)
    }

    pub fn uninstall(&self, extension_id: String) -> Result<(), String> {
        let safe_id = sanitize_ext_id(&extension_id)?;
        let mut list = self.list_installed();
        list.retain(|e| e.id != safe_id);
        self.write_json_atomic(&self.installed_file, &list)?;

        let script_path = self.scripts_dir.join(format!("{safe_id}.js"));
        if script_path.exists() {
            let _ = fs::remove_file(script_path);
        }
        let backup_path = self.scripts_dir.join(format!("{safe_id}.js.bak"));
        if backup_path.exists() {
            let _ = fs::remove_file(backup_path);
        }
        let prefs_path = self.prefs_dir.join(format!("{safe_id}.json"));
        if prefs_path.exists() {
            let _ = fs::remove_file(prefs_path);
        }
        let cookies_path = self.cookies_dir.join(format!("{safe_id}.json"));
        if cookies_path.exists() {
            let _ = fs::remove_file(cookies_path);
        }
        if let Ok(mut clients) = self.ext_clients.lock() {
            clients.remove(&safe_id);
        }
        self.invalidate_runtime_caches(&safe_id);
        if let Ok(mut cache) = self.catalog_cache.lock() {
            for item in cache.iter_mut() {
                if item.id == safe_id {
                    item.installed = false;
                    item.installed_version = None;
                    item.update_available = false;
                }
            }
            let _ = self.write_json_atomic(&self.catalog_cache_file, &*cache);
        }
        Ok(())
    }

    pub fn toggle_enabled(&self, extension_id: String, enabled: bool) -> Result<ExtInstalledEntry, String> {
        let safe_id = sanitize_ext_id(&extension_id)?;
        let mut list = self.list_installed();
        let entry = list
            .iter_mut()
            .find(|e| e.id == safe_id)
            .ok_or_else(|| format!("Extension '{safe_id}' is not installed"))?;
        entry.enabled = enabled;
        let updated = entry.clone();
        self.write_json_atomic(&self.installed_file, &list)?;
        Ok(updated)
    }

    pub fn rollback(&self, extension_id: String) -> Result<ExtInstalledEntry, String> {
        let safe_id = sanitize_ext_id(&extension_id)?;
        let script_path = self.scripts_dir.join(format!("{safe_id}.js"));
        let backup_path = self.scripts_dir.join(format!("{safe_id}.js.bak"));
        if !backup_path.is_file() {
            return Err("No previous backup script is available to roll back".to_string());
        }
        let bytes = fs::read(&backup_path)
            .map_err(|e| format!("Failed reading backup script: {e}"))?;
        self.write_bytes_atomic(&script_path, &bytes)?;
        let _ = fs::remove_file(&backup_path);
        let sha256_hex = hex::encode(Sha256::digest(&bytes));
        let mut list = self.list_installed();
        let entry = list
            .iter_mut()
            .find(|e| e.id == safe_id)
            .ok_or_else(|| format!("Extension '{safe_id}' is not installed"))?;
        entry.sha256 = Some(sha256_hex);
        entry.has_backup = false;
        let updated = entry.clone();
        self.write_json_atomic(&self.installed_file, &list)?;
        self.invalidate_runtime_caches(&safe_id);
        Ok(updated)
    }

    pub fn get_network_overrides(&self, extension_id: String) -> Result<ExtNetworkOverrides, String> {
        let safe_id = sanitize_ext_id(&extension_id)?;
        let prefs_path = self.prefs_dir.join(format!("{safe_id}.json"));
        let map = load_prefs_public(&prefs_path);
        Ok(ExtNetworkOverrides {
            cookie: map
                .get("__ws_cookie")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            user_agent: map
                .get("__ws_user_agent")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
        })
    }

    pub fn set_network_overrides(
        &self,
        extension_id: String,
        cookie: Option<String>,
        user_agent: Option<String>,
    ) -> Result<(), String> {
        let safe_id = sanitize_ext_id(&extension_id)?;
        let prefs_path = self.prefs_dir.join(format!("{safe_id}.json"));
        let mut map = load_prefs_public(&prefs_path);
        match cookie.map(|s| s.trim().to_string()) {
            Some(c) if !c.is_empty() => {
                map.insert("__ws_cookie".to_string(), serde_json::Value::String(c));
            }
            _ => {
                map.remove("__ws_cookie");
            }
        }
        match user_agent.map(|s| s.trim().to_string()) {
            Some(ua) if !ua.is_empty() => {
                map.insert("__ws_user_agent".to_string(), serde_json::Value::String(ua));
            }
            _ => {
                map.remove("__ws_user_agent");
            }
        }
        save_prefs_public(&prefs_path, &map);
        self.invalidate_runtime_caches(&safe_id);
        Ok(())
    }

    fn domain_overrides_arc(&self) -> Arc<HashMap<String, String>> {
        let map = self
            .domain_overrides
            .lock()
            .map(|g| g.domains.clone())
            .unwrap_or_default();
        Arc::new(map)
    }

    pub fn get_domain_overrides(&self) -> ExtDomainOverrides {
        self.domain_overrides
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn apply_domain_overrides_record(
        &self,
        next: ExtDomainOverrides,
    ) -> Result<ExtDomainOverrides, String> {
        let bytes = serde_json::to_vec_pretty(&next)
            .map_err(|e| format!("Failed serializing domain overrides: {e}"))?;
        self.write_bytes_atomic(&self.domain_overrides_file, &bytes)?;
        if let Ok(mut guard) = self.domain_overrides.lock() {
            *guard = next.clone();
        }
        if let Ok(mut sc) = self.search_cache.lock() {
            sc.clear();
        }
        if let Ok(mut dc) = self.detail_cache.lock() {
            dc.clear();
        }
        if let Ok(mut vc) = self.video_cache.lock() {
            vc.clear();
        }
        self.reset_all_nuvio_health();
        Ok(next)
    }

    pub fn save_domain_overrides(
        &self,
        raw_text: &str,
        source_url: Option<String>,
    ) -> Result<ExtDomainOverrides, String> {
        let domains = parse_domain_overrides_input(raw_text)?;
        let clean_source = source_url
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let next = ExtDomainOverrides {
            source_url: clean_source,
            domains,
            updated_at: Some(chrono::Utc::now().timestamp_millis()),
        };
        self.apply_domain_overrides_record(next)
    }

    pub async fn import_domain_overrides_from_url(
        &self,
        url: String,
    ) -> Result<ExtDomainOverrides, String> {
        const MAX_DOMAIN_MAP_BYTES: usize = 512 * 1024;
        let valid_url = validate_public_http_url(&url, "domain overrides url")?;
        let resp = self
            .http
            .get(&valid_url)
            .send()
            .await
            .map_err(|e| format!("Failed fetching domain overrides: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!(
                "Domain overrides URL returned HTTP {}",
                resp.status()
            ));
        }
        if let Some(len) = resp.content_length() {
            if len as usize > MAX_DOMAIN_MAP_BYTES {
                return Err("Domain overrides file exceeds 512 KB limit".to_string());
            }
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed reading domain overrides body: {e}"))?;
        if bytes.len() > MAX_DOMAIN_MAP_BYTES {
            return Err("Domain overrides file exceeds 512 KB limit".to_string());
        }
        let text = String::from_utf8(bytes.to_vec())
            .map_err(|_| "Domain overrides response is not valid UTF-8".to_string())?;
        self.save_domain_overrides(&text, Some(valid_url))
    }

    pub fn clear_domain_overrides(&self) -> Result<ExtDomainOverrides, String> {
        self.apply_domain_overrides_record(ExtDomainOverrides::default())
    }

    pub fn export_repo_urls(&self) -> Vec<String> {
        self.list_repos().into_iter().map(|r| r.url).collect()
    }

    pub fn import_repo_urls(&self, urls: &[String]) -> Result<usize, String> {
        let mut repos = self.list_repos();
        let mut added = 0usize;
        let now_ms = chrono::Utc::now().timestamp_millis();
        for raw in urls {
            let Ok(valid) = validate_public_http_url(raw.trim(), "repository url") else {
                continue;
            };
            if repos.iter().any(|r| r.url == valid) {
                continue;
            }
            repos.push(ExtRepo {
                name: Self::derive_repo_name(&valid),
                url: valid,
                added_at: now_ms,
                last_fetched_at: None,
                last_error: None,
                extension_count: 0,
                enabled: true,
            });
            added += 1;
        }
        if added > 0 {
            self.write_json_atomic(&self.repos_file, &repos)?;
        }
        Ok(added)
    }

    pub fn merge_sync_repos(&self, repo_urls: Vec<String>) -> Result<Vec<ExtRepo>, String> {
        let mut repos = self.list_repos();
        let mut changed = false;
        let now_ms = chrono::Utc::now().timestamp_millis();
        for raw in repo_urls {
            let Ok(valid) = validate_public_http_url(raw.trim(), "repository url") else {
                continue;
            };
            if repos.iter().any(|r| r.url == valid) {
                continue;
            }
            repos.push(ExtRepo {
                name: Self::derive_repo_name(&valid),
                url: valid,
                added_at: now_ms,
                last_fetched_at: None,
                last_error: None,
                extension_count: 0,
                enabled: true,
            });
            changed = true;
        }
        if changed {
            self.write_json_atomic(&self.repos_file, &repos)?;
        }
        Ok(repos)
    }

    fn load_installed_and_script(
        &self,
        extension_id: &str,
    ) -> Result<(ExtInstalledEntry, String, PathBuf), String> {
        let safe_id = sanitize_ext_id(extension_id)?;
        let entry = self
            .list_installed()
            .into_iter()
            .find(|e| e.id == safe_id)
            .ok_or_else(|| format!("Extension '{safe_id}' is not installed"))?;
        let script_path = self.scripts_dir.join(format!("{safe_id}.js"));
        let script = fs::read_to_string(&script_path)
            .map_err(|e| format!("Failed reading installed script for '{}': {e}", entry.name))?;
        let prefs_path = self.prefs_dir.join(format!("{safe_id}.json"));
        Ok((entry, script, prefs_path))
    }

    fn get_or_create_client(&self, safe_id: &str) -> Result<Client, String> {
        let mut guard = self
            .ext_clients
            .lock()
            .map_err(|_| "Extension client pool poisoned".to_string())?;
        if let Some(existing) = guard.get(safe_id) {
            return Ok(existing.clone());
        }
        let client = build_extension_http_client()?;
        guard.insert(safe_id.to_string(), client.clone());
        Ok(client)
    }

    pub async fn search(
        &self,
        extension_id: String,
        query: String,
        page: u32,
    ) -> Result<ExtSearchPage, String> {
        let (entry, script, prefs_path) = self.load_installed_and_script(&extension_id)?;
        if entry.is_nuvio() {
            return Err(format!(
                "'{}' is a Nuvio stream resolver plugin and is used automatically when opening titles.",
                entry.name
            ));
        }
        let client = self.get_or_create_client(&entry.id)?;
        let page_num = page.max(1);
        let trimmed = query.trim();
        let cache_key = format!("{}:search:{}:{page_num}", entry.id, trimmed.to_lowercase());
        if let Ok(guard) = self.search_cache.lock() {
            if let Some((at, cached)) = guard.get(&cache_key) {
                if at.elapsed() < SEARCH_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }
        let call_expr = if trimmed.is_empty() {
            format!("__ext.getPopular({page_num})")
        } else {
            let q_json = serde_json::to_string(trimmed).unwrap_or_else(|_| "\"\"".to_string());
            format!("__ext.search({q_json}, {page_num}, [])")
        };
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            call_expr,
            self.domain_overrides_arc(),
        )
        .await?;
        let normalized = normalize_search_page(&raw);
        if let Ok(mut guard) = self.search_cache.lock() {
            if guard.len() >= MAX_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(cache_key, (Instant::now(), normalized.clone()));
        }
        Ok(normalized)
    }

    pub async fn latest(&self, extension_id: String, page: u32) -> Result<ExtSearchPage, String> {
        let (entry, script, prefs_path) = self.load_installed_and_script(&extension_id)?;
        if entry.is_nuvio() {
            return Err(format!(
                "'{}' is a Nuvio stream resolver plugin and is used automatically when opening titles.",
                entry.name
            ));
        }
        let client = self.get_or_create_client(&entry.id)?;
        let page_num = page.max(1);
        let cache_key = format!("{}:latest:{page_num}", entry.id);
        if let Ok(guard) = self.search_cache.lock() {
            if let Some((at, cached)) = guard.get(&cache_key) {
                if at.elapsed() < SEARCH_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            format!("__ext.getLatestUpdates({page_num})"),
            self.domain_overrides_arc(),
        )
        .await?;
        let normalized = normalize_search_page(&raw);
        if let Ok(mut guard) = self.search_cache.lock() {
            if guard.len() >= MAX_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(cache_key, (Instant::now(), normalized.clone()));
        }
        Ok(normalized)
    }

    pub async fn get_preferences(&self, extension_id: String) -> Result<Vec<ExtPrefEntry>, String> {
        let (entry, script, prefs_path) = self.load_installed_and_script(&extension_id)?;
        if entry.is_nuvio() {
            return Ok(Vec::new());
        }
        let client = self.get_or_create_client(&entry.id)?;
        let saved = load_prefs_public(&prefs_path);
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            "__ext.getSourcePreferences()".to_string(),
            self.domain_overrides_arc(),
        )
        .await?;
        Ok(normalize_preferences(&raw, &saved))
    }

    pub fn set_preference(
        &self,
        extension_id: String,
        key: String,
        value: serde_json::Value,
    ) -> Result<(), String> {
        let safe_id = sanitize_ext_id(&extension_id)?;
        let clean_key = key.trim();
        if clean_key.is_empty() {
            return Err("Preference key is required".to_string());
        }
        let prefs_path = self.prefs_dir.join(format!("{safe_id}.json"));
        let mut map = load_prefs_public(&prefs_path);
        map.insert(clean_key.to_string(), value);
        save_prefs_public(&prefs_path, &map);
        self.invalidate_runtime_caches(&safe_id);
        Ok(())
    }

    pub async fn get_detail(
        &self,
        extension_id: String,
        url: String,
    ) -> Result<ExtDetail, String> {
        let (entry, script, prefs_path) = self.load_installed_and_script(&extension_id)?;
        if entry.is_nuvio() {
            return Err(format!(
                "'{}' is a Nuvio stream resolver plugin and is used automatically when opening titles.",
                entry.name
            ));
        }
        let client = self.get_or_create_client(&entry.id)?;
        let cache_key = format!("{}:detail:{url}", entry.id);
        if let Ok(guard) = self.detail_cache.lock() {
            if let Some((at, cached)) = guard.get(&cache_key) {
                if at.elapsed() < DETAIL_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }
        let url_json = serde_json::to_string(&url).unwrap_or_else(|_| "\"\"".to_string());
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            format!("__ext.getDetail({url_json})"),
            self.domain_overrides_arc(),
        )
        .await?;
        let normalized = normalize_detail(&raw, &url);
        if let Ok(mut guard) = self.detail_cache.lock() {
            if guard.len() >= MAX_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(cache_key, (Instant::now(), normalized.clone()));
        }
        Ok(normalized)
    }

    pub async fn get_video_list(
        &self,
        extension_id: String,
        episode_url: String,
    ) -> Result<Vec<ExtVideoSource>, String> {
        let (entry, script, prefs_path) = self.load_installed_and_script(&extension_id)?;
        if entry.is_nuvio() {
            return Err(format!(
                "'{}' is a Nuvio stream resolver plugin and is used automatically when opening titles.",
                entry.name
            ));
        }
        let client = self.get_or_create_client(&entry.id)?;
        let cache_key = format!("{}:video:{episode_url}", entry.id);
        if let Ok(guard) = self.video_cache.lock() {
            if let Some((at, cached)) = guard.get(&cache_key) {
                if at.elapsed() < VIDEO_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }
        let url_json =
            serde_json::to_string(&episode_url).unwrap_or_else(|_| "\"\"".to_string());
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            format!("__ext.getVideoList({url_json})"),
            self.domain_overrides_arc(),
        )
        .await?;
        let normalized = normalize_video_list(&raw);
        if !normalized.is_empty() {
            if let Ok(mut guard) = self.video_cache.lock() {
                if guard.len() >= MAX_CACHE_ENTRIES {
                    guard.clear();
                }
                guard.insert(cache_key, (Instant::now(), normalized.clone()));
            }
        }
        Ok(normalized)
    }

    pub async fn get_nuvio_streams_detailed(
        &self,
        extension_id: String,
        tmdb_id: String,
        media_type: String,
        season: Option<u32>,
        episode: Option<u32>,
    ) -> Result<NuvioStreamsOutcome, String> {
        let (entry, script, prefs_path) = self.load_installed_and_script(&extension_id)?;
        if !entry.enabled || !entry.is_nuvio() {
            return Ok(NuvioStreamsOutcome {
                streams: Vec::new(),
                non_http_count: 0,
                telemetry: ExtHttpTelemetry::default(),
            });
        }
        let cache_key = format!(
            "{}:{}:{}:{}:{}",
            entry.id,
            tmdb_id,
            media_type,
            season.unwrap_or(0),
            episode.unwrap_or(0)
        );
        if let Ok(guard) = self.nuvio_stream_cache.lock() {
            if let Some((at, cached)) = guard.get(&cache_key) {
                if at.elapsed() < NUVIO_STREAM_CACHE_TTL {
                    return Ok(NuvioStreamsOutcome {
                        streams: cached.clone(),
                        non_http_count: 0,
                        telemetry: ExtHttpTelemetry::default(),
                    });
                }
            }
        }
        let client = self.get_or_create_client(&entry.id)?;
        let report = run_nuvio_get_streams_with_telemetry(
            client,
            script,
            entry,
            prefs_path,
            tmdb_id,
            media_type,
            season,
            episode,
            self.domain_overrides_arc(),
        )
        .await?;
        let non_http_count = count_non_http_nuvio_entries(&report.value);
        let streams = normalize_nuvio_streams(&report.value);
        if !streams.is_empty() {
            if let Ok(mut guard) = self.nuvio_stream_cache.lock() {
                if guard.len() >= MAX_CACHE_ENTRIES {
                    guard.clear();
                }
                guard.insert(cache_key, (Instant::now(), streams.clone()));
            }
        }
        Ok(NuvioStreamsOutcome {
            streams,
            non_http_count,
            telemetry: report.telemetry,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "hits live GitHub raw manifest for end-to-end verification"]
    async fn live_mallyd11_playback_diagnostic_end_to_end() {
        let dir = std::env::temp_dir().join(format!("ws_ext_e2e_{}", uuid::Uuid::new_v4()));
        let mgr = ExtensionManager::new(&dir).expect("init manager");
        let repo_url =
            "https://raw.githubusercontent.com/Mallyd11/mangayomi-anime-extensions/main/anime_index.json";
        let repo = mgr.add_repo(repo_url.to_string()).await.expect("add repo");
        println!("Added repo: {}", repo.name);

        let catalog = mgr.fetch_catalog().await.expect("fetch catalog");
        println!("Catalog entries (JS anime): {}", catalog.len());
        let diag = catalog
            .iter()
            .find(|e| e.id == "918273645")
            .expect("Playback Diagnostic present");
        assert_eq!(diag.name, "Playback Diagnostic");

        let installed = mgr.install("918273645".to_string()).await.expect("install");
        println!("Installed: {} v{}", installed.name, installed.version);

        let page = mgr
            .search("918273645".to_string(), String::new(), 1)
            .await
            .expect("getPopular");
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].url, "diag");

        let detail = mgr
            .get_detail("918273645".to_string(), "diag".to_string())
            .await
            .expect("getDetail");
        assert_eq!(detail.episodes.len(), 6);
        println!("Episodes: {:?}", detail.episodes.iter().map(|e| &e.name).collect::<Vec<_>>());

        let videos = mgr
            .get_video_list("918273645".to_string(), "hls-hdr".to_string())
            .await
            .expect("getVideoList");
        assert_eq!(videos.len(), 1);
        assert!(videos[0].url.contains("bipbop_4x3"));
        assert!(videos[0].headers.contains_key("Referer"));
        assert!(videos[0].headers.contains_key("User-Agent"));
        println!("Resolved hls-hdr: {} headers={:?}", videos[0].url, videos[0].headers);

        mgr.uninstall("918273645".to_string()).expect("uninstall");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    #[ignore = "hits live AnimeHeaven & GitHub manifest for real scraping verification"]
    async fn live_animeheaven_scrape_and_prefs_check() {
        let dir = std::env::temp_dir().join(format!("ws_ext_ah_{}", uuid::Uuid::new_v4()));
        let mgr = ExtensionManager::new(&dir).expect("init manager");
        let repo_url =
            "https://raw.githubusercontent.com/Mallyd11/mangayomi-anime-extensions/main/anime_index.json";
        mgr.add_repo(repo_url.to_string()).await.expect("add repo");
        mgr.fetch_catalog().await.expect("fetch catalog");
        let installed = mgr
            .install("-1744325818".to_string())
            .await
            .expect("install AnimeHeaven");
        assert_eq!(installed.name, "AnimeHeaven");

        let popular = mgr
            .search("-1744325818".to_string(), String::new(), 1)
            .await
            .expect("popular");
        println!("AnimeHeaven popular count: {}", popular.items.len());
        if let Some(first) = popular.items.first() {
            println!("First popular: {} -> {}", first.name, first.url);
            let detail = mgr
                .get_detail("-1744325818".to_string(), first.url.clone())
                .await
                .expect("detail");
            println!("Detail: {} ({} eps)", detail.name, detail.episodes.len());
        }

        // Also test getSourcePreferences parsing on AniKoto (1356478902)
        mgr.install("1356478902".to_string()).await.expect("install AniKoto");
        let prefs = mgr
            .get_preferences("1356478902".to_string())
            .await
            .expect("prefs");
        println!("AniKoto prefs count: {}", prefs.len());
        assert!(!prefs.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_and_import_repo_urls_deduplicates_and_rejects_private_urls() {
        let dir = std::env::temp_dir().join(format!("ws_ext_backup_{}", uuid::Uuid::new_v4()));
        let mgr = ExtensionManager::new(&dir).expect("init manager");
        let urls = vec![
            "https://example.com/owner/repo/anime_index.json".to_string(),
            "https://example.com/owner/repo/anime_index.json".to_string(),
            "http://127.0.0.1/local_index.json".to_string(),
            "http://169.254.169.254/latest/meta-data/".to_string(),
            "https://cdn.example.org/ext/index.json".to_string(),
        ];
        let added = mgr.import_repo_urls(&urls).expect("import urls");
        assert_eq!(added, 2);

        let exported = mgr.export_repo_urls();
        assert_eq!(exported.len(), 2);
        assert!(exported.contains(&"https://example.com/owner/repo/anime_index.json".to_string()));
        assert!(exported.contains(&"https://cdn.example.org/ext/index.json".to_string()));

        // Re-importing the same URLs adds zero duplicates.
        let added_again = mgr.import_repo_urls(&exported).expect("re-import urls");
        assert_eq!(added_again, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_nuvio_mangayomi_and_rejects_cloudstream_or_stremio_manifests() {
        let nuvio_json = r#"{
            "name": "Sample Nuvio Repo",
            "version": "1.0.0",
            "scrapers": [
                {
                    "id": "My.Scraper 1",
                    "name": "My Scraper",
                    "description": "Resolves HLS links",
                    "version": "1.2.0",
                    "supportedTypes": ["movie", "tv"],
                    "filename": "providers/my-scraper.js",
                    "logo": "assets/icon.png",
                    "contentLanguage": ["en", "hi"]
                },
                {
                    "id": "ssrf-bad",
                    "name": "Bad Local",
                    "filename": "http://127.0.0.1/evil.js"
                }
            ]
        }"#;
        let parsed = parse_repo_manifest_json(
            "https://example.com/repo/manifest.json",
            nuvio_json,
        )
        .expect("parse nuvio");
        assert_eq!(parsed.repo_name.as_deref(), Some("Sample Nuvio Repo"));
        assert_eq!(parsed.entries.len(), 1);
        let entry = &parsed.entries[0];
        assert_eq!(entry.id, "nuvio-my-scraper-1");
        assert_eq!(entry.kind, EXT_KIND_NUVIO);
        assert_eq!(
            entry.source_code_url,
            "https://example.com/repo/providers/my-scraper.js"
        );
        assert_eq!(entry.icon_url, "https://example.com/repo/assets/icon.png");
        assert_eq!(entry.lang, "en/hi");
        assert_eq!(entry.supported_types, vec!["movie", "tv"]);
        assert_eq!(entry.description, "Resolves HLS links");

        let mangayomi_json = r#"[{
            "id": 12345,
            "name": "AnimeSrc",
            "version": "0.1.0",
            "lang": "en",
            "sourceCodeUrl": "https://example.com/src.js",
            "baseUrl": "https://anime.example.com"
        }]"#;
        let mp = parse_repo_manifest_json(
            "https://example.com/anime_index.json",
            mangayomi_json,
        )
        .expect("parse mangayomi");
        assert_eq!(mp.entries.len(), 1);
        assert_eq!(mp.entries[0].kind, EXT_KIND_MANGAYOMI);

        let cs_err = parse_repo_manifest_json(
            "https://example.com/repo.json",
            r#"{"name":"CS","pluginLists":["https://example.com/plugins.json"]}"#,
        )
        .expect_err("reject cloudstream");
        assert!(cs_err.contains("CloudStream"));

        let stremio_err = parse_repo_manifest_json(
            "https://example.com/manifest.json",
            r#"{"id":"org.test","name":"Test","version":"1.0","resources":["stream"]}"#,
        )
        .expect_err("reject stremio");
        assert!(stremio_err.contains("Stremio"));

        // Backward-compatible deserialization of legacy installed.json entry without kind/description/supportedTypes
        let legacy: ExtInstalledEntry = serde_json::from_str(
            r#"{
                "id": "999",
                "name": "Legacy",
                "version": "1.0.0",
                "lang": "en",
                "iconUrl": "",
                "sourceCodeUrl": "https://example.com/a.js",
                "baseUrl": "https://example.com",
                "isNsfw": false,
                "hasCloudflare": false,
                "repoUrl": "https://example.com/index.json",
                "installedAt": 1
            }"#,
        )
        .expect("legacy deserialize");
        assert_eq!(legacy.kind, EXT_KIND_MANGAYOMI);
        assert!(!legacy.is_nuvio());
        assert!(legacy.supported_types.is_empty());
    }

    #[test]
    fn catalog_update_check_prevents_cross_repo_downgrades_and_normalizes_semver() {
        assert!(is_catalog_update_available("1.0.1", "1.0.3", false));
        assert!(is_catalog_update_available("1.0.1", "2.0", false));
        assert!(!is_catalog_update_available("1.0.3", "1.0.1", false));
        assert!(!is_catalog_update_available("1.0.3", "1.0.1", true));
        assert!(!is_catalog_update_available("1.0", "1.0.0", true));
        assert!(!is_catalog_update_available("1.0", "1.0.0", false));
        assert!(is_catalog_update_available("nightly-a", "nightly-b", true));
        assert!(!is_catalog_update_available("nightly-a", "nightly-b", false));
    }

    #[test]
    fn merge_catalog_slots_prefers_earlier_repo_deterministically() {
        let mut repos = vec![
            ExtRepo {
                url: "https://primary.example/manifest.json".to_string(),
                name: "Primary".to_string(),
                added_at: 1,
                last_fetched_at: None,
                last_error: None,
                extension_count: 0,
                enabled: true,
            },
            ExtRepo {
                url: "https://secondary.example/manifest.json".to_string(),
                name: "Secondary".to_string(),
                added_at: 2,
                last_fetched_at: None,
                last_error: None,
                extension_count: 0,
                enabled: true,
            },
        ];
        let mk_entry = |ver: &str, url: &str| ParsedRepoEntry {
            id: "nuvio-demo".to_string(),
            name: "Demo".to_string(),
            version: ver.to_string(),
            lang: "en".to_string(),
            icon_url: String::new(),
            source_code_url: url.to_string(),
            base_url: String::new(),
            is_nsfw: false,
            has_cloudflare: false,
            kind: EXT_KIND_NUVIO.to_string(),
            description: String::new(),
            supported_types: vec!["movie".to_string()],
        };
        let slots = vec![
            Some(Ok(ParsedRepoManifest {
                repo_name: Some("Primary Repo".to_string()),
                entries: vec![mk_entry("1.0.3", "https://primary.example/demo.js")],
            })),
            Some(Ok(ParsedRepoManifest {
                repo_name: Some("Secondary Repo".to_string()),
                entries: vec![mk_entry("1.0.1", "https://secondary.example/demo.js")],
            })),
        ];
        let (merged, errors) = ExtensionManager::merge_catalog_slots_deterministic(
            &mut repos,
            slots,
            &HashMap::new(),
            1234,
        );
        assert!(errors.is_empty());
        let picked = merged.get("nuvio-demo").expect("merged entry");
        assert_eq!(picked.version, "1.0.3");
        assert_eq!(picked.repo_url, "https://primary.example/manifest.json");
    }

    #[tokio::test]
    async fn toggle_repo_disables_repo_prunes_cache_and_skips_fetch() {
        let dir = std::env::temp_dir().join(format!("ws_ext_toggle_{}", uuid::Uuid::new_v4()));
        let mgr = ExtensionManager::new(&dir).expect("init manager");
        let repo_url = "https://example.com/owner/repo/anime_index.json".to_string();
        mgr.import_repo_urls(std::slice::from_ref(&repo_url))
            .expect("import repo");

        if let Ok(mut cache) = mgr.catalog_cache.lock() {
            cache.push(ExtCatalogEntry {
                id: "ext-1".to_string(),
                name: "Sample Ext".to_string(),
                version: "1.0.0".to_string(),
                lang: "en".to_string(),
                icon_url: String::new(),
                source_code_url: "https://example.com/owner/repo/ext.js".to_string(),
                base_url: String::new(),
                is_nsfw: false,
                has_cloudflare: false,
                repo_url: repo_url.clone(),
                installed: false,
                installed_version: None,
                update_available: false,
                kind: EXT_KIND_MANGAYOMI.to_string(),
                description: String::new(),
                supported_types: Vec::new(),
            });
        }

        let disabled = mgr.toggle_repo(repo_url.clone(), false).expect("disable repo");
        assert!(!disabled.enabled);
        assert!(mgr.catalog_cache.lock().expect("cache lock").is_empty());

        let fetched = mgr.fetch_catalog().await.expect("fetch with all disabled");
        assert!(fetched.is_empty());

        let reenabled = mgr.toggle_repo(repo_url, true).expect("re-enable repo");
        assert!(reenabled.enabled);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn video_cache_invalidates_per_extension_and_globally() {
        let dir = std::env::temp_dir().join(format!("ws_ext_vcache_{}", uuid::Uuid::new_v4()));
        let mgr = ExtensionManager::new(&dir).expect("init manager");
        let sample_video = ExtVideoSource {
            url: "https://cdn.example/video.m3u8".to_string(),
            quality: "1080p".to_string(),
            headers: HashMap::new(),
            subtitles: Vec::new(),
        };

        if let Ok(mut vc) = mgr.video_cache.lock() {
            vc.insert(
                "ext-a:video:/ep1".to_string(),
                (Instant::now(), vec![sample_video.clone()]),
            );
            vc.insert(
                "ext-b:video:/ep1".to_string(),
                (Instant::now(), vec![sample_video]),
            );
        }

        mgr.invalidate_runtime_caches("ext-a");
        {
            let vc = mgr.video_cache.lock().expect("video cache lock");
            assert!(!vc.contains_key("ext-a:video:/ep1"));
            assert!(vc.contains_key("ext-b:video:/ep1"));
        }

        mgr.clear_all_runtime_caches();
        assert!(mgr.video_cache.lock().expect("video cache lock").is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
