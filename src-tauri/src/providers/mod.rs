pub mod config;
pub mod configurable;
pub mod native;

use async_trait::async_trait;
use config::{default_providers_config, validate_providers_config, ProvidersConfigFile};
use configurable::ConfigurableJsonProvider;
pub use native::NativeProviderStatus;
use native::{builtin_native_providers, NativeProviderEntry};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub has_home: bool,
    #[serde(default)]
    pub has_movies: bool,
    #[serde(default)]
    pub has_series: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderMediaItem {
    pub id: String,
    pub title: String,
    pub poster: String,
    pub media_type: String,
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderEpisode {
    pub id: String,
    pub season: u32,
    pub episode: u32,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDubVariant {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderMediaDetails {
    pub id: String,
    pub title: String,
    pub poster: String,
    pub description: String,
    pub media_type: String,
    pub episodes: Vec<ProviderEpisode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dubs: Vec<ProviderDubVariant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSubtitleTrack {
    pub url: String,
    pub lang: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStreamSource {
    pub url: String,
    pub quality: String,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub subtitles: Vec<ProviderSubtitleTrack>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayStreamResult {
    pub mode: String,
    pub source: ProviderStreamSource,
}

#[async_trait]
pub trait MediaProvider: Send + Sync {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn kind(&self) -> &str;
    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String>;
    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String>;
    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String>;
    fn supported_feeds(&self) -> (bool, bool, bool) {
        (false, false, false)
    }
    async fn get_feed(&self, _feed: &str) -> Result<Vec<ProviderMediaItem>, String> {
        Ok(Vec::new())
    }
}

pub struct ProviderRegistry {
    config_path: PathBuf,
    native_states_path: PathBuf,
    providers: RwLock<Vec<Arc<dyn MediaProvider>>>,
    native_providers: Vec<NativeProviderEntry>,
    native_enabled: RwLock<HashMap<String, bool>>,
}

impl ProviderRegistry {
    pub fn load_or_init(app_data_dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(app_data_dir)
            .map_err(|e| format!("Failed to create app data directory: {e}"))?;
        let config_path = app_data_dir.join("providers.json");
        let native_states_path = app_data_dir.join("native_providers.json");

        if !config_path.exists() {
            let default_cfg = default_providers_config();
            let raw = serde_json::to_string_pretty(&default_cfg)
                .map_err(|e| format!("Failed to serialize default providers.json: {e}"))?;
            std::fs::write(&config_path, raw)
                .map_err(|e| format!("Failed to write default providers.json: {e}"))?;
        }

        let native_providers = builtin_native_providers();
        let persisted_states: HashMap<String, bool> = std::fs::read_to_string(&native_states_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<HashMap<String, bool>>(&raw).ok())
            .unwrap_or_default();

        let mut initial_enabled = HashMap::new();
        for entry in &native_providers {
            let enabled = persisted_states
                .get(entry.id)
                .copied()
                .unwrap_or(entry.default_enabled);
            initial_enabled.insert(entry.id.to_string(), enabled);
        }

        let registry = Self {
            config_path,
            native_states_path,
            providers: RwLock::new(Vec::new()),
            native_providers,
            native_enabled: RwLock::new(initial_enabled),
        };
        registry.reload()?;
        Ok(registry)
    }

    pub fn list_native_status(&self) -> Vec<NativeProviderStatus> {
        let enabled_map = self
            .native_enabled
            .read()
            .unwrap_or_else(|e| e.into_inner());
        self.native_providers
            .iter()
            .map(|entry| {
                let (has_home, has_movies, has_series) = entry.provider.supported_feeds();
                let enabled = enabled_map
                    .get(entry.id)
                    .copied()
                    .unwrap_or(entry.default_enabled);
                NativeProviderStatus {
                    id: entry.id.to_string(),
                    name: entry.name.to_string(),
                    kind: entry.provider.kind().to_string(),
                    description: entry.description.to_string(),
                    enabled,
                    default_enabled: entry.default_enabled,
                    configured: entry.provider.is_configured(),
                    status_note: entry.provider.runtime_note(),
                    has_home,
                    has_movies,
                    has_series,
                }
            })
            .collect()
    }

    pub fn set_native_enabled(
        &self,
        provider_id: &str,
        enabled: bool,
    ) -> Result<Vec<NativeProviderStatus>, String> {
        let clean = provider_id.trim();
        let Some(entry) = self.native_providers.iter().find(|e| e.id == clean) else {
            return Err(format!("Unknown native provider '{clean}'."));
        };
        let snapshot = {
            let mut guard = self
                .native_enabled
                .write()
                .map_err(|_| "Native provider state lock poisoned".to_string())?;
            guard.insert(entry.id.to_string(), enabled);
            guard.clone()
        };
        let pretty = serde_json::to_string_pretty(&snapshot)
            .map_err(|e| format!("Failed to serialize native_providers.json: {e}"))?;
        let tmp_path = self.native_states_path.with_extension("json.tmp");
        std::fs::write(&tmp_path, pretty)
            .map_err(|e| format!("Failed to write temp native_providers.json: {e}"))?;
        std::fs::rename(&tmp_path, &self.native_states_path)
            .map_err(|e| format!("Failed to replace native_providers.json: {e}"))?;
        Ok(self.list_native_status())
    }

    pub fn config_path_string(&self) -> String {
        self.config_path.to_string_lossy().to_string()
    }

    pub fn read_config_json(&self) -> Result<String, String> {
        std::fs::read_to_string(&self.config_path)
            .map_err(|e| format!("Failed to read providers.json: {e}"))
    }

    pub fn save_config_json(&self, raw_json: &str) -> Result<Vec<ProviderInfo>, String> {
        let parsed: ProvidersConfigFile = serde_json::from_str(raw_json)
            .map_err(|e| format!("Invalid providers.json syntax: {e}"))?;
        validate_providers_config(&parsed)?;
        let pretty = serde_json::to_string_pretty(&parsed)
            .map_err(|e| format!("Failed to format providers.json: {e}"))?;

        let tmp_path = self.config_path.with_extension("json.tmp");
        std::fs::write(&tmp_path, pretty)
            .map_err(|e| format!("Failed to write temp providers.json: {e}"))?;
        std::fs::rename(&tmp_path, &self.config_path)
            .map_err(|e| format!("Failed to replace providers.json: {e}"))?;

        self.build_and_store(&parsed)
    }

    pub fn reload(&self) -> Result<Vec<ProviderInfo>, String> {
        let raw = self.read_config_json()?;
        let parsed: ProvidersConfigFile = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid providers.json syntax: {e}"))?;
        validate_providers_config(&parsed)?;
        self.build_and_store(&parsed)
    }

    fn build_and_store(&self, cfg: &ProvidersConfigFile) -> Result<Vec<ProviderInfo>, String> {
        let mut loaded: Vec<Arc<dyn MediaProvider>> = Vec::new();
        for entry in &cfg.providers {
            if !entry.enabled {
                continue;
            }
            match entry.kind.trim().to_ascii_lowercase().as_str() {
                "json_rest" => {
                    loaded.push(Arc::new(ConfigurableJsonProvider::new(entry.clone())));
                }
                other => {
                    return Err(format!(
                        "Provider '{}' has unsupported kind '{other}' (expected 'json_rest').",
                        entry.id
                    ));
                }
            }
        }

        {
            let mut guard = self
                .providers
                .write()
                .map_err(|_| "Provider registry lock poisoned".to_string())?;
            *guard = loaded;
        }
        let infos = self.list();
        Ok(infos)
    }

    pub fn list(&self) -> Vec<ProviderInfo> {
        self.list_arcs()
            .into_iter()
            .map(|p| {
                let (has_home, has_movies, has_series) = p.supported_feeds();
                ProviderInfo {
                    id: p.id().to_string(),
                    name: p.name().to_string(),
                    kind: p.kind().to_string(),
                    has_home,
                    has_movies,
                    has_series,
                }
            })
            .collect()
    }

    pub fn list_arcs(&self) -> Vec<Arc<dyn MediaProvider>> {
        let mut out = Vec::new();
        if let Ok(guard) = self.providers.read() {
            out.extend(guard.iter().cloned());
        }
        let enabled_map = self
            .native_enabled
            .read()
            .unwrap_or_else(|e| e.into_inner());
        for entry in &self.native_providers {
            let is_enabled = enabled_map
                .get(entry.id)
                .copied()
                .unwrap_or(entry.default_enabled);
            if is_enabled && entry.provider.is_configured() {
                out.push(entry.provider.clone() as Arc<dyn MediaProvider>);
            }
        }
        out
    }

    pub fn get(&self, provider_id: &str) -> Result<Arc<dyn MediaProvider>, String> {
        {
            let guard = self
                .providers
                .read()
                .map_err(|_| "Provider registry lock poisoned".to_string())?;
            if let Some(found) = guard.iter().find(|p| p.id() == provider_id) {
                return Ok(found.clone());
            }
        }
        if let Some(entry) = self.native_providers.iter().find(|e| e.id == provider_id) {
            let is_enabled = self
                .native_enabled
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(entry.id)
                .copied()
                .unwrap_or(entry.default_enabled);
            if !is_enabled {
                return Err(format!(
                    "Provider '{}' is disabled. Enable it in Plugins / Repos.",
                    entry.name
                ));
            }
            if !entry.provider.is_configured() {
                return Err(entry
                    .provider
                    .runtime_note()
                    .unwrap_or_else(|| format!("Provider '{}' is not configured.", entry.name)));
            }
            return Ok(entry.provider.clone() as Arc<dyn MediaProvider>);
        }
        Err(format!("Provider '{provider_id}' not found or disabled."))
    }
}

#[cfg(test)]
mod registry_tests {
    use super::*;

    #[test]
    fn registers_builtin_native_providers_and_persists_toggle_state() {
        let dir = std::env::temp_dir().join(format!("ws_native_reg_{}", uuid::Uuid::new_v4()));
        let reg = ProviderRegistry::load_or_init(&dir).expect("init registry");

        let statuses = reg.list_native_status();
        let ids: Vec<&str> = statuses.iter().map(|s| s.id.as_str()).collect();
        assert!(ids.contains(&"moviebox"));
        assert!(ids.contains(&"fourkhdhub"));
        assert!(ids.contains(&"dramachi"));
        assert!(ids.contains(&"bdix-circleftp"));
        assert!(ids.contains(&"bdix-dhakaflix"));

        // Default enabled & configured native providers appear in list()
        let active_ids: Vec<String> = reg.list().into_iter().map(|p| p.id).collect();
        assert!(active_ids.contains(&"fourkhdhub".to_string()));
        assert!(active_ids.contains(&"dramachi".to_string()));
        assert!(!active_ids.contains(&"bdix-circleftp".to_string()));

        // Toggle 4KHDHub off and CircleFTP on, verify reload persists
        reg.set_native_enabled("fourkhdhub", false).unwrap();
        reg.set_native_enabled("bdix-circleftp", true).unwrap();

        let reloaded = ProviderRegistry::load_or_init(&dir).expect("reload registry");
        let reloaded_ids: Vec<String> = reloaded.list().into_iter().map(|p| p.id).collect();
        assert!(!reloaded_ids.contains(&"fourkhdhub".to_string()));
        assert!(reloaded_ids.contains(&"bdix-circleftp".to_string()));
        assert!(reloaded.get("fourkhdhub").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_native_provider_toggle_returns_error() {
        let dir = std::env::temp_dir().join(format!("ws_native_unknown_{}", uuid::Uuid::new_v4()));
        let reg = ProviderRegistry::load_or_init(&dir).expect("init registry");
        assert!(reg.set_native_enabled("does-not-exist", true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
