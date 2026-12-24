use crate::diagnostics::{compare_semver, log_info};
use crate::extensions::models::{
    sanitize_ext_id, ExtCatalogEntry, ExtDetail, ExtInstalledEntry, ExtManifest, ExtPrefEntry,
    ExtRepo, ExtSearchPage, ExtVideoSource,
};
use crate::extensions::runtime::{
    build_extension_http_client, load_prefs_public, normalize_detail, normalize_preferences,
    normalize_search_page, normalize_video_list, run_extension_call, save_prefs_public,
};
use crate::repo::validate_http_url;
use reqwest::Client;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const MAX_SCRIPT_BYTES: usize = 5 * 1024 * 1024;

pub struct ExtensionManager {
    base_dir: PathBuf,
    repos_file: PathBuf,
    installed_file: PathBuf,
    scripts_dir: PathBuf,
    prefs_dir: PathBuf,
    http: Client,
    ext_clients: Mutex<HashMap<String, Client>>,
    catalog_cache: Mutex<Vec<ExtCatalogEntry>>,
}

impl ExtensionManager {
    pub fn new(app_data_dir: &Path) -> Result<Self, String> {
        let base_dir = app_data_dir.join("extensions");
        let scripts_dir = base_dir.join("scripts");
        let prefs_dir = base_dir.join("prefs");
        fs::create_dir_all(&scripts_dir)
            .map_err(|e| format!("Failed creating extensions/scripts dir: {e}"))?;
        fs::create_dir_all(&prefs_dir)
            .map_err(|e| format!("Failed creating extensions/prefs dir: {e}"))?;

        let http = Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(10))
            .user_agent("WinStream/0.2")
            .build()
            .map_err(|e| format!("Failed initializing extension manager HTTP client: {e}"))?;

        Ok(Self {
            repos_file: base_dir.join("repos.json"),
            installed_file: base_dir.join("installed.json"),
            base_dir,
            scripts_dir,
            prefs_dir,
            http,
            ext_clients: Mutex::new(HashMap::new()),
            catalog_cache: Mutex::new(Vec::new()),
        })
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
        let valid_url = validate_http_url(url, "repository url")?;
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
        let valid_url = validate_http_url(url.trim(), "repository url")?;
        let manifests = self.fetch_repo_manifests(&valid_url).await?;
        let _ = self.base_dir.exists();
        let mut repos = self.list_repos();
        let repo = ExtRepo {
            name: Self::derive_repo_name(&valid_url),
            url: valid_url.clone(),
            added_at: chrono::Utc::now().timestamp_millis(),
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

    pub fn remove_repo(&self, url: String) -> Result<(), String> {
        let clean = url.trim();
        let mut repos = self.list_repos();
        repos.retain(|r| r.url != clean);
        self.write_json_atomic(&self.repos_file, &repos)?;
        if let Ok(mut cache) = self.catalog_cache.lock() {
            cache.retain(|entry| entry.repo_url != clean);
        }
        Ok(())
    }

    pub async fn fetch_catalog(&self) -> Result<Vec<ExtCatalogEntry>, String> {
        let repos = self.list_repos();
        let installed_map: HashMap<String, ExtInstalledEntry> = self
            .list_installed()
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect();

        let mut merged: HashMap<String, ExtCatalogEntry> = HashMap::new();
        let mut errors: Vec<String> = Vec::new();

        for repo in repos {
            match self.fetch_repo_manifests(&repo.url).await {
                Ok(manifests) => {
                    for m in manifests {
                        // Filter to JS extensions only (sourceCodeLanguage == 1 or omitted/.js url)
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
                            repo_url: repo.url.clone(),
                            installed: installed_entry.is_some(),
                            installed_version: installed_entry.map(|i| i.version.clone()),
                            update_available,
                        });
                    }
                }
                Err(err) => {
                    errors.push(format!("{}: {err}", repo.name));
                }
            }
        }

        if merged.is_empty() && !errors.is_empty() {
            return Err(errors.join(" | "));
        }

        let mut list: Vec<ExtCatalogEntry> = merged.into_values().collect();
        list.sort_by_key(|a| a.name.to_lowercase());
        if let Ok(mut cache) = self.catalog_cache.lock() {
            *cache = list.clone();
        }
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

        let script_url = validate_http_url(&target.source_code_url, "extension script url")?;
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
        fs::write(&script_path, script_text.as_bytes())
            .map_err(|e| format!("Failed saving extension script: {e}"))?;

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
        };

        let mut list = self.list_installed();
        list.retain(|e| e.id != safe_id);
        list.push(installed.clone());
        list.sort_by_key(|a| a.name.to_lowercase());
        self.write_json_atomic(&self.installed_file, &list)?;

        if let Ok(mut cache) = self.catalog_cache.lock() {
            for item in cache.iter_mut() {
                if item.id == safe_id {
                    item.installed = true;
                    item.installed_version = Some(installed.version.clone());
                    item.update_available = false;
                }
            }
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
        let prefs_path = self.prefs_dir.join(format!("{safe_id}.json"));
        if prefs_path.exists() {
            let _ = fs::remove_file(prefs_path);
        }
        if let Ok(mut clients) = self.ext_clients.lock() {
            clients.remove(&safe_id);
        }
        if let Ok(mut cache) = self.catalog_cache.lock() {
            for item in cache.iter_mut() {
                if item.id == safe_id {
                    item.installed = false;
                    item.installed_version = None;
                    item.update_available = false;
                }
            }
        }
        Ok(())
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
        let call_expr = if trimmed.is_empty() {
            format!("__ext.getPopular({page_num})")
        } else {
            let q_json = serde_json::to_string(trimmed).unwrap_or_else(|_| "\"\"".to_string());
            format!("__ext.search({q_json}, {page_num}, [])")
        };
        let raw = run_extension_call(client, script, entry, prefs_path, call_expr).await?;
        Ok(normalize_search_page(&raw))
    }

    pub async fn latest(&self, extension_id: String, page: u32) -> Result<ExtSearchPage, String> {
        let (entry, script, prefs_path) = self.load_installed_and_script(&extension_id)?;
        let client = self.get_or_create_client(&entry.id)?;
        let page_num = page.max(1);
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            format!("__ext.getLatestUpdates({page_num})"),
        )
        .await?;
        Ok(normalize_search_page(&raw))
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
        Ok(())
    }

    pub async fn get_detail(
        &self,
        extension_id: String,
        url: String,
    ) -> Result<ExtDetail, String> {
        let (entry, script, prefs_path) = self.load_installed_and_script(&extension_id)?;
        let client = self.get_or_create_client(&entry.id)?;
        let url_json = serde_json::to_string(&url).unwrap_or_else(|_| "\"\"".to_string());
        let raw = run_extension_call(
            client,
            script,
            entry,
            prefs_path,
            format!("__ext.getDetail({url_json})"),
        )
        .await?;
        Ok(normalize_detail(&raw, &url))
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
}
