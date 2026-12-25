pub mod config;
pub mod configurable;

use async_trait::async_trait;
use config::{default_providers_config, validate_providers_config, ProvidersConfigFile};
use configurable::ConfigurableJsonProvider;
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
    providers: RwLock<Vec<Arc<dyn MediaProvider>>>,
}

impl ProviderRegistry {
    pub fn load_or_init(app_data_dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(app_data_dir)
            .map_err(|e| format!("Failed to create app data directory: {e}"))?;
        let config_path = app_data_dir.join("providers.json");

        if !config_path.exists() {
            let default_cfg = default_providers_config();
            let raw = serde_json::to_string_pretty(&default_cfg)
                .map_err(|e| format!("Failed to serialize default providers.json: {e}"))?;
            std::fs::write(&config_path, raw)
                .map_err(|e| format!("Failed to write default providers.json: {e}"))?;
        }

        let registry = Self {
            config_path,
            providers: RwLock::new(Vec::new()),
        };
        registry.reload()?;
        Ok(registry)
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

        let infos = loaded
            .iter()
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
            .collect();

        let mut guard = self
            .providers
            .write()
            .map_err(|_| "Provider registry lock poisoned".to_string())?;
        *guard = loaded;
        Ok(infos)
    }

    pub fn list(&self) -> Vec<ProviderInfo> {
        let Ok(guard) = self.providers.read() else {
            return Vec::new();
        };
        guard
            .iter()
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
        let Ok(guard) = self.providers.read() else {
            return Vec::new();
        };
        guard.iter().cloned().collect()
    }

    pub fn get(&self, provider_id: &str) -> Result<Arc<dyn MediaProvider>, String> {
        let guard = self
            .providers
            .read()
            .map_err(|_| "Provider registry lock poisoned".to_string())?;
        guard
            .iter()
            .find(|p| p.id() == provider_id)
            .cloned()
            .ok_or_else(|| format!("Provider '{provider_id}' not found or disabled."))
    }
}
