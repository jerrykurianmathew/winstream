use crate::diagnostics::{compare_semver, log_info};
use crate::extensions::models::{
    sanitize_ext_id, ExtCatalogEntry, ExtDetail, ExtInstalledEntry, ExtManifest,
    ExtNetworkOverrides, ExtPrefEntry, ExtRepo, ExtRepoTestResult, ExtSearchPage, ExtVideoSource,
};
use crate::extensions::runtime::{
    build_extension_http_client, load_prefs_public, normalize_detail, normalize_preferences,
    normalize_search_page, normalize_video_list, run_extension_call, save_prefs_public,
};
use crate::repo::validate_public_http_url;
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_SCRIPT_BYTES: usize = 5 * 1024 * 1024;
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(120);
const DETAIL_CACHE_TTL: Duration = Duration::from_secs(300);
const MAX_CACHE_ENTRIES: usize = 128;

pub struct ExtensionManager {
    base_dir: PathBuf,
    repos_file: PathBuf,
    installed_file: PathBuf,
    catalog_cache_file: PathBuf,
    scripts_dir: PathBuf,
    prefs_dir: PathBuf,
    cookies_dir: PathBuf,
    http: Client,
    ext_clients: Mutex<HashMap<String, Client>>,
    catalog_cache: Mutex<Vec<ExtCatalogEntry>>,
    search_cache: Mutex<HashMap<String, (Instant, ExtSearchPage)>>,
    detail_cache: Mutex<HashMap<String, (Instant, ExtDetail)>>,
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
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(10))
            .redirect(crate::providers::native::public_redirect_policy(5))
            .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
            .user_agent("WinStream/0.3")
            .build()
            .map_err(|e| format!("Failed initializing extension manager HTTP client: {e}"))?;

        let catalog_cache_file = base_dir.join("catalog_cache.json");
        let disk_cache = fs::read_to_string(&catalog_cache_file)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<ExtCatalogEntry>>(&raw).ok())
            .unwrap_or_default();

        Ok(Self {
            repos_file: base_dir.join("repos.json"),
            installed_file: base_dir.join("installed.json"),
            catalog_cache_file,
            base_dir,
            scripts_dir,
            prefs_dir,
            cookies_dir,
            http,
            ext_clients: Mutex::new(HashMap::new()),
            catalog_cache: Mutex::new(disk_cache),
            search_cache: Mutex::new(HashMap::new()),
            detail_cache: Mutex::new(HashMap::new()),
        })
    }

    fn invalidate_runtime_caches(&self, safe_id: &str) {
        let prefix = format!("{safe_id}:");
        if let Ok(mut sc) = self.search_cache.lock() {
            sc.retain(|k, _| !k.starts_with(&prefix));
        }
        if let Ok(mut dc) = self.detail_cache.lock() {
            dc.retain(|k, _| !k.starts_with(&prefix));
        }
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

    async fn fetch_repo_manifests(&self, url: &str) -> Result<Vec<ExtManifest>, String> {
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
        let parsed: Vec<ExtManifest> = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid anime_index.json manifest: {e}"))?;
        Ok(parsed)
    }

    pub async fn add_repo(&self, url: String) -> Result<ExtRepo, String> {
        let valid_url = validate_public_http_url(url.trim(), "repository url")?;
        let manifests = self.fetch_repo_manifests(&valid_url).await?;
        let _ = self.base_dir.exists();
        let mut repos = self.list_repos();
        let repo = ExtRepo {
            name: Self::derive_repo_name(&valid_url),
            url: valid_url.clone(),
            added_at: chrono::Utc::now().timestamp_millis(),
            last_fetched_at: Some(chrono::Utc::now().timestamp_millis()),
            last_error: None,
            extension_count: manifests.len(),
        };
        repos.retain(|r| r.url != valid_url);
        repos.push(repo.clone());
        self.write_json_atomic(&self.repos_file, &repos)?;
        log_info(
            "ext",
            format!("Added extension repo '{}' ({} entries)", repo.name, manifests.len()),
        );
        Ok(repo)
    }

    pub async fn test_repo(&self, url: String) -> Result<ExtRepoTestResult, String> {
        let started = Instant::now();
        let clean = url.trim().to_string();
        match self.fetch_repo_manifests(&clean).await {
            Ok(manifests) => Ok(ExtRepoTestResult {
                ok: true,
                url: clean,
                extension_count: manifests.len(),
                latency_ms: started.elapsed().as_millis() as u64,
                message: format!("Reachable — {} entries found", manifests.len()),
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

    pub async fn fetch_catalog(&self) -> Result<Vec<ExtCatalogEntry>, String> {
        let mut repos = self.list_repos();
        if repos.is_empty() {
            if let Ok(mut cache) = self.catalog_cache.lock() {
                cache.clear();
            }
            return Ok(Vec::new());
        }
        let installed_map: HashMap<String, ExtInstalledEntry> = self
            .list_installed()
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect();

        // Fetch all repositories concurrently
        let mut join_set = tokio::task::JoinSet::new();
        for (idx, repo) in repos.iter().enumerate() {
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
                    serde_json::from_str::<Vec<ExtManifest>>(&text)
                        .map_err(|e| format!("Invalid anime_index.json manifest: {e}"))
                }
                .await;
                (idx, res)
            });
        }

        let mut merged: HashMap<String, ExtCatalogEntry> = HashMap::new();
        let mut errors: Vec<String> = Vec::new();
        let now_ms = chrono::Utc::now().timestamp_millis();

        while let Some(joined) = join_set.join_next().await {
            let Ok((idx, res)) = joined else {
                continue;
            };
            let repo_url = repos[idx].url.clone();
            let repo_name = repos[idx].name.clone();
            match res {
                Ok(manifests) => {
                    repos[idx].last_fetched_at = Some(now_ms);
                    repos[idx].last_error = None;
                    repos[idx].extension_count = manifests.len();
                    for m in manifests {
                        let is_js = m.source_code_language.unwrap_or(1) == 1
                            || m.source_code_url.to_ascii_lowercase().ends_with(".js");
                        if m.is_manga || !is_js || m.source_code_url.trim().is_empty() {
                            continue;
                        }
                        let Ok(safe_id) = sanitize_ext_id(&m.id) else {
                            continue;
                        };
                        let installed_entry = installed_map.get(&safe_id);
                        let update_available = installed_entry.is_some_and(|inst| {
                            compare_semver(&inst.version, &m.version)
                                || (!m.version.is_empty() && inst.version != m.version)
                        });
                        merged.entry(safe_id.clone()).or_insert(ExtCatalogEntry {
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
                            repo_url: repo_url.clone(),
                            installed: installed_entry.is_some(),
                            installed_version: installed_entry.map(|i| i.version.clone()),
                            update_available,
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
        let raw = run_extension_call(client, script, entry, prefs_path, call_expr).await?;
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
        let client = self.get_or_create_client(&entry.id)?;
        let saved = load_prefs_public(&prefs_path);
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            "__ext.getSourcePreferences()".to_string(),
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
        let client = self.get_or_create_client(&entry.id)?;
        let url_json =
            serde_json::to_string(&episode_url).unwrap_or_else(|_| "\"\"".to_string());
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            format!("__ext.getVideoList({url_json})"),
        )
        .await?;
        Ok(normalize_video_list(&raw))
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
}
