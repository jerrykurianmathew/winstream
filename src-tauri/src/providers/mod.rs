pub mod config;
pub mod configurable;
pub mod native;

use async_trait::async_trait;
use config::{default_providers_config, validate_providers_config, ProvidersConfigFile};
use configurable::ConfigurableJsonProvider;
pub use native::moviebox::{
    normalize_secret_encoding, validate_moviebox_header_field, validate_moviebox_hosts,
    validate_moviebox_referer, MovieBoxConfig, MovieBoxConfigInput, MovieBoxConfigStatus,
    MovieBoxNativeProvider, MovieBoxPersistedSettings,
};
pub use native::NativeProviderStatus;
use native::{builtin_native_providers, NativeProviderEntry, UrlOrigin};
use crate::secrets::{SecretStore, MOVIEBOX_SECRET_KEY};
use serde_json::Value;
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
pub struct JsonProviderStatus {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderBackupState {
    #[serde(default)]
    pub native_enabled: HashMap<String, bool>,
    #[serde(default)]
    pub native_endpoints: HashMap<String, String>,
    #[serde(default)]
    pub moviebox_non_secret: Option<MovieBoxPersistedSettings>,
    #[serde(default)]
    pub json_provider_enabled: HashMap<String, bool>,
}

pub struct ProviderRegistry {
    config_path: PathBuf,
    native_states_path: PathBuf,
    secrets: Arc<dyn SecretStore>,
    providers: RwLock<Vec<Arc<dyn MediaProvider>>>,
    native_providers: Vec<NativeProviderEntry>,
    moviebox_provider: Arc<MovieBoxNativeProvider>,
    native_enabled: RwLock<HashMap<String, bool>>,
    native_endpoints: RwLock<HashMap<String, String>>,
    moviebox_settings: RwLock<Option<MovieBoxPersistedSettings>>,
}

fn load_native_state_file(
    path: &Path,
) -> (
    HashMap<String, bool>,
    Option<MovieBoxPersistedSettings>,
    HashMap<String, String>,
) {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return (HashMap::new(), None, HashMap::new());
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return (HashMap::new(), None, HashMap::new());
    };
    // Support both new structured format `{ "enabled": {...}, "moviebox": {...}, "endpoints": {...} }`
    // and legacy flat `{ "provider-id": true }` map.
    if let Some(enabled_obj) = val.get("enabled").and_then(Value::as_object) {
        let enabled = enabled_obj
            .iter()
            .filter_map(|(k, v)| v.as_bool().map(|b| (k.clone(), b)))
            .collect();
        let mb = val
            .get("moviebox")
            .and_then(|m| serde_json::from_value::<MovieBoxPersistedSettings>(m.clone()).ok());
        let endpoints = val
            .get("endpoints")
            .and_then(Value::as_object)
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        (enabled, mb, endpoints)
    } else if let Some(obj) = val.as_object() {
        let enabled = obj
            .iter()
            .filter_map(|(k, v)| v.as_bool().map(|b| (k.clone(), b)))
            .collect();
        (enabled, None, HashMap::new())
    } else {
        (HashMap::new(), None, HashMap::new())
    }
}

impl ProviderRegistry {
    pub fn load_or_init(app_data_dir: &Path, secrets: Arc<dyn SecretStore>) -> Result<Self, String> {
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

        let (persisted_states, mb_settings, persisted_endpoints) =
            load_native_state_file(&native_states_path);
        let stored_secret = secrets.get_secret(MOVIEBOX_SECRET_KEY).ok().flatten();
        let mb_cfg = MovieBoxConfig::resolve(mb_settings.as_ref(), stored_secret.as_deref());
        let moviebox_provider = Arc::new(MovieBoxNativeProvider::new(mb_cfg));
        let native_providers = builtin_native_providers(moviebox_provider.clone());

        let mut initial_enabled = HashMap::new();
        let mut applied_endpoints = HashMap::new();
        for entry in &native_providers {
            let enabled = persisted_states
                .get(entry.id)
                .copied()
                .unwrap_or(entry.default_enabled);
            initial_enabled.insert(entry.id.to_string(), enabled);
            if entry.id != "moviebox" {
                if let Some(raw_ep) = persisted_endpoints.get(entry.id) {
                    let trimmed = raw_ep.trim();
                    if !trimmed.is_empty() {
                        match entry.provider.set_endpoint_override(Some(trimmed)) {
                            Ok(()) => {
                                let normalized = entry
                                    .provider
                                    .current_endpoint()
                                    .unwrap_or_else(|| trimmed.to_string());
                                applied_endpoints.insert(entry.id.to_string(), normalized);
                            }
                            Err(err) => {
                                crate::diagnostics::log_warn(
                                    "providers",
                                    format!(
                                        "Ignoring invalid persisted endpoint for '{}': {err}",
                                        entry.id
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        }

        let registry = Self {
            config_path,
            native_states_path,
            secrets,
            providers: RwLock::new(Vec::new()),
            native_providers,
            moviebox_provider,
            native_enabled: RwLock::new(initial_enabled),
            native_endpoints: RwLock::new(applied_endpoints),
            moviebox_settings: RwLock::new(mb_settings),
        };
        registry.reload()?;
        Ok(registry)
    }

    fn persist_native_state(&self) -> Result<(), String> {
        let enabled = self
            .native_enabled
            .read()
            .map_err(|_| "Native provider state lock poisoned".to_string())?
            .clone();
        let endpoints = self
            .native_endpoints
            .read()
            .map_err(|_| "Native provider endpoints lock poisoned".to_string())?
            .clone();
        let mb = self
            .moviebox_settings
            .read()
            .map_err(|_| "MovieBox settings lock poisoned".to_string())?
            .clone();
        let payload = serde_json::json!({
            "enabled": enabled,
            "moviebox": mb,
            "endpoints": endpoints,
        });
        let pretty = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("Failed to serialize native_providers.json: {e}"))?;
        let tmp_path = self.native_states_path.with_extension("json.tmp");
        std::fs::write(&tmp_path, pretty)
            .map_err(|e| format!("Failed to write temp native_providers.json: {e}"))?;
        std::fs::rename(&tmp_path, &self.native_states_path)
            .map_err(|e| format!("Failed to replace native_providers.json: {e}"))?;
        Ok(())
    }

    pub fn get_moviebox_config(&self) -> MovieBoxConfigStatus {
        self.moviebox_provider.status_snapshot()
    }

    pub fn save_moviebox_config(
        &self,
        input: MovieBoxConfigInput,
    ) -> Result<Vec<NativeProviderStatus>, String> {
        let valid_hosts = validate_moviebox_hosts(&input.hosts, false)?;
        let encoding = normalize_secret_encoding(input.secret_encoding.as_deref())?;
        let referer =
            validate_moviebox_referer(input.stream_referer.as_deref().unwrap_or(""), false)?;
        let cert_sha256 = validate_moviebox_header_field(
            "Client-Build Certificate SHA-256",
            input.client_build_cert_sha256.as_deref().unwrap_or(""),
            256,
        )?;
        let build_salt = validate_moviebox_header_field(
            "Client-Build Salt",
            input.client_build_salt.as_deref().unwrap_or(""),
            256,
        )?;
        let package_name = validate_moviebox_header_field(
            "GSLB Package Name",
            input.gslb_package_name.as_deref().unwrap_or(""),
            256,
        )?;
        let device_id = validate_moviebox_header_field(
            "GSLB Device ID",
            input.gslb_device_id.as_deref().unwrap_or(""),
            256,
        )?;
        let app_id = validate_moviebox_header_field(
            "App ID",
            input.app_id.as_deref().unwrap_or(""),
            128,
        )?;
        let region = validate_moviebox_header_field(
            "Region",
            input.region.as_deref().unwrap_or(""),
            64,
        )?;
        let ua = validate_moviebox_header_field(
            "User-Agent",
            input.user_agent.as_deref().unwrap_or(""),
            512,
        )?;
        let stream_ua = validate_moviebox_header_field(
            "Stream Playback User-Agent",
            input.stream_user_agent.as_deref().unwrap_or(""),
            512,
        )?;

        if let Some(raw_secret) = input
            .secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            // Verify key decodes cleanly before persisting to SecretStore.
            configurable::decode_signing_key(raw_secret, Some(&encoding))
                .map_err(|e| format!("Invalid MovieBox signing key: {e}"))?;
            self.secrets
                .set_secret(MOVIEBOX_SECRET_KEY, raw_secret)
                .map_err(|e| format!("Failed to store MovieBox secret: {e:?}"))?;
        } else if let Ok(Some(existing)) = self.secrets.get_secret(MOVIEBOX_SECRET_KEY) {
            if !existing.trim().is_empty() {
                configurable::decode_signing_key(existing.trim(), Some(&encoding)).map_err(
                    |e| {
                        format!(
                            "Existing stored MovieBox signing key is incompatible with '{encoding}' encoding: {e}"
                        )
                    },
                )?;
            }
        }

        let persisted = MovieBoxPersistedSettings {
            hosts: valid_hosts,
            secret_encoding: encoding,
            client_build_cert_sha256: cert_sha256,
            client_build_salt: build_salt,
            gslb_package_name: package_name,
            gslb_device_id: device_id,
            app_id,
            region,
            user_agent: ua,
            stream_user_agent: stream_ua,
            stream_referer: referer,
        };
        {
            let mut guard = self
                .moviebox_settings
                .write()
                .map_err(|_| "MovieBox settings lock poisoned".to_string())?;
            *guard = Some(persisted.clone());
        }
        self.persist_native_state()?;

        let stored_secret = self.secrets.get_secret(MOVIEBOX_SECRET_KEY).ok().flatten();
        let resolved = MovieBoxConfig::resolve(Some(&persisted), stored_secret.as_deref());
        self.moviebox_provider.update_config(resolved);
        Ok(self.list_native_status())
    }

    pub fn clear_moviebox_config(&self) -> Result<Vec<NativeProviderStatus>, String> {
        let _ = self.secrets.delete_secret(MOVIEBOX_SECRET_KEY);
        {
            let mut guard = self
                .moviebox_settings
                .write()
                .map_err(|_| "MovieBox settings lock poisoned".to_string())?;
            *guard = None;
        }
        self.persist_native_state()?;
        let resolved = MovieBoxConfig::resolve(None, None);
        self.moviebox_provider.update_config(resolved);
        Ok(self.list_native_status())
    }

    pub fn export_backup_state(&self) -> ProviderBackupState {
        let native_enabled = self
            .native_enabled
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let native_endpoints = self
            .native_endpoints
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let moviebox_non_secret = self
            .moviebox_settings
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let json_provider_enabled = self
            .list_json_status()
            .unwrap_or_default()
            .into_iter()
            .map(|p| (p.id, p.enabled))
            .collect();
        ProviderBackupState {
            native_enabled,
            native_endpoints,
            moviebox_non_secret,
            json_provider_enabled,
        }
    }

    pub fn save_native_provider_endpoint(
        &self,
        provider_id: &str,
        url: &str,
    ) -> Result<Vec<NativeProviderStatus>, String> {
        let clean = provider_id.trim();
        if clean == "moviebox" {
            return Err("Use the MovieBox configuration dialog to update MovieBox hosts.".to_string());
        }
        let Some(entry) = self.native_providers.iter().find(|e| e.id == clean) else {
            return Err(format!("Unknown native provider '{clean}'."));
        };
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Err(
                "Endpoint URL cannot be empty. Use Reset to Default to clear a custom URL."
                    .to_string(),
            );
        }
        entry.provider.set_endpoint_override(Some(trimmed))?;
        let normalized = entry
            .provider
            .current_endpoint()
            .unwrap_or_else(|| trimmed.to_string());
        {
            let mut guard = self
                .native_endpoints
                .write()
                .map_err(|_| "Native provider endpoints lock poisoned".to_string())?;
            guard.insert(entry.id.to_string(), normalized);
        }
        self.persist_native_state()?;
        Ok(self.list_native_status())
    }

    pub fn clear_native_provider_endpoint(
        &self,
        provider_id: &str,
    ) -> Result<Vec<NativeProviderStatus>, String> {
        let clean = provider_id.trim();
        if clean == "moviebox" {
            return Err("Use the MovieBox configuration dialog to clear MovieBox settings.".to_string());
        }
        let Some(entry) = self.native_providers.iter().find(|e| e.id == clean) else {
            return Err(format!("Unknown native provider '{clean}'."));
        };
        entry.provider.set_endpoint_override(None)?;
        {
            let mut guard = self
                .native_endpoints
                .write()
                .map_err(|_| "Native provider endpoints lock poisoned".to_string())?;
            guard.remove(entry.id);
        }
        self.persist_native_state()?;
        Ok(self.list_native_status())
    }

    pub fn import_backup_state(&self, backup: &ProviderBackupState) -> Result<usize, String> {
        let mut restored = 0usize;
        let mut native_changed = false;

        if !backup.native_enabled.is_empty() {
            let mut guard = self
                .native_enabled
                .write()
                .map_err(|_| "Native provider state lock poisoned".to_string())?;
            for entry in &self.native_providers {
                if let Some(&enabled) = backup.native_enabled.get(entry.id) {
                    guard.insert(entry.id.to_string(), enabled);
                    native_changed = true;
                    restored += 1;
                }
            }
        }

        if !backup.native_endpoints.is_empty() {
            let mut ep_guard = self
                .native_endpoints
                .write()
                .map_err(|_| "Native provider endpoints lock poisoned".to_string())?;
            for entry in &self.native_providers {
                if entry.id == "moviebox" {
                    continue;
                }
                if let Some(raw_ep) = backup.native_endpoints.get(entry.id) {
                    let trimmed = raw_ep.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if entry.provider.set_endpoint_override(Some(trimmed)).is_ok() {
                        let normalized = entry
                            .provider
                            .current_endpoint()
                            .unwrap_or_else(|| trimmed.to_string());
                        ep_guard.insert(entry.id.to_string(), normalized);
                        native_changed = true;
                        restored += 1;
                    }
                }
            }
        }

        if let Some(ref mb) = backup.moviebox_non_secret {
            let hosts_ok = validate_moviebox_hosts(&mb.hosts, false);
            let encoding_ok = normalize_secret_encoding(Some(&mb.secret_encoding));
            let referer_ok = validate_moviebox_referer(&mb.stream_referer, false);
            if let (Ok(valid_hosts), Ok(encoding), Ok(referer)) =
                (hosts_ok, encoding_ok, referer_ok)
            {
                let sanitized = MovieBoxPersistedSettings {
                    hosts: valid_hosts,
                    secret_encoding: encoding,
                    client_build_cert_sha256: validate_moviebox_header_field(
                        "Client-Build Certificate SHA-256",
                        &mb.client_build_cert_sha256,
                        256,
                    )
                    .unwrap_or_default(),
                    client_build_salt: validate_moviebox_header_field(
                        "Client-Build Salt",
                        &mb.client_build_salt,
                        256,
                    )
                    .unwrap_or_default(),
                    gslb_package_name: validate_moviebox_header_field(
                        "GSLB Package Name",
                        &mb.gslb_package_name,
                        256,
                    )
                    .unwrap_or_default(),
                    gslb_device_id: validate_moviebox_header_field(
                        "GSLB Device ID",
                        &mb.gslb_device_id,
                        256,
                    )
                    .unwrap_or_default(),
                    app_id: validate_moviebox_header_field("App ID", &mb.app_id, 128)
                        .unwrap_or_default(),
                    region: validate_moviebox_header_field("Region", &mb.region, 64)
                        .unwrap_or_default(),
                    user_agent: validate_moviebox_header_field("User-Agent", &mb.user_agent, 512)
                        .unwrap_or_default(),
                    stream_user_agent: validate_moviebox_header_field(
                        "Stream Playback User-Agent",
                        &mb.stream_user_agent,
                        512,
                    )
                    .unwrap_or_default(),
                    stream_referer: referer,
                };
                {
                    let mut guard = self
                        .moviebox_settings
                        .write()
                        .map_err(|_| "MovieBox settings lock poisoned".to_string())?;
                    *guard = Some(sanitized.clone());
                }
                let stored_secret = self.secrets.get_secret(MOVIEBOX_SECRET_KEY).ok().flatten();
                let resolved = MovieBoxConfig::resolve(Some(&sanitized), stored_secret.as_deref());
                self.moviebox_provider.update_config(resolved);
                native_changed = true;
                restored += 1;
            }
        }

        if native_changed {
            self.persist_native_state()?;
        }

        if !backup.json_provider_enabled.is_empty() {
            let raw = self.read_config_json()?;
            let mut parsed: ProvidersConfigFile = serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid providers.json syntax: {e}"))?;
            let mut json_changed = false;
            for entry in &mut parsed.providers {
                if let Some(&enabled) = backup.json_provider_enabled.get(&entry.id) {
                    if entry.enabled != enabled {
                        entry.enabled = enabled;
                        json_changed = true;
                    }
                    restored += 1;
                }
            }
            if json_changed {
                self.write_providers_config_file(&parsed)?;
                self.build_and_store(&parsed)?;
            }
        }

        Ok(restored)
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
                    env_vars: entry
                        .provider
                        .env_vars()
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                    config_source: entry.provider.config_source().to_string(),
                    requires_restart_for_env: true,
                    supports_ui_config: entry.provider.supports_ui_config(),
                    endpoint_url: entry.provider.current_endpoint(),
                    default_endpoint_url: entry.provider.default_endpoint(),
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
        {
            let mut guard = self
                .native_enabled
                .write()
                .map_err(|_| "Native provider state lock poisoned".to_string())?;
            guard.insert(entry.id.to_string(), enabled);
        }
        self.persist_native_state()?;
        Ok(self.list_native_status())
    }

    pub fn config_path_string(&self) -> String {
        self.config_path.to_string_lossy().to_string()
    }

    pub fn read_config_json(&self) -> Result<String, String> {
        std::fs::read_to_string(&self.config_path)
            .map_err(|e| format!("Failed to read providers.json: {e}"))
    }

    fn write_providers_config_file(&self, cfg: &ProvidersConfigFile) -> Result<(), String> {
        validate_providers_config(cfg)?;
        let pretty = serde_json::to_string_pretty(cfg)
            .map_err(|e| format!("Failed to format providers.json: {e}"))?;
        let tmp_path = self.config_path.with_extension("json.tmp");
        std::fs::write(&tmp_path, pretty)
            .map_err(|e| format!("Failed to write temp providers.json: {e}"))?;
        std::fs::rename(&tmp_path, &self.config_path)
            .map_err(|e| format!("Failed to replace providers.json: {e}"))?;
        Ok(())
    }

    pub fn list_json_status(&self) -> Result<Vec<JsonProviderStatus>, String> {
        let raw = self.read_config_json()?;
        let parsed: ProvidersConfigFile = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid providers.json syntax: {e}"))?;
        let has_ep = |opt: &Option<config::EndpointSpec>| {
            opt.as_ref().is_some_and(|e| !e.path().trim().is_empty())
        };
        Ok(parsed
            .providers
            .into_iter()
            .map(|entry| {
                let has_home = has_ep(&entry.endpoints.home);
                let has_movies = has_ep(&entry.endpoints.movies);
                let has_series = has_ep(&entry.endpoints.series);
                JsonProviderStatus {
                    id: entry.id,
                    name: entry.name,
                    kind: entry.kind,
                    enabled: entry.enabled,
                    has_home,
                    has_movies,
                    has_series,
                }
            })
            .collect())
    }

    pub fn set_json_provider_enabled(
        &self,
        provider_id: &str,
        enabled: bool,
    ) -> Result<Vec<JsonProviderStatus>, String> {
        let clean = provider_id.trim();
        let raw = self.read_config_json()?;
        let mut parsed: ProvidersConfigFile = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid providers.json syntax: {e}"))?;
        let Some(entry) = parsed.providers.iter_mut().find(|e| e.id == clean) else {
            return Err(format!("Unknown JSON REST provider '{clean}'."));
        };
        entry.enabled = enabled;
        self.write_providers_config_file(&parsed)?;
        self.build_and_store(&parsed)?;
        self.list_json_status()
    }

    pub fn save_config_json(&self, raw_json: &str) -> Result<Vec<ProviderInfo>, String> {
        let parsed: ProvidersConfigFile = serde_json::from_str(raw_json)
            .map_err(|e| format!("Invalid providers.json syntax: {e}"))?;
        self.write_providers_config_file(&parsed)?;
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

    pub fn enabled_bdix_allowlist(&self) -> Vec<(UrlOrigin, Option<String>)> {
        let enabled_map = self
            .native_enabled
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for entry in &self.native_providers {
            let is_enabled = enabled_map
                .get(entry.id)
                .copied()
                .unwrap_or(entry.default_enabled);
            if is_enabled {
                out.extend(entry.provider.bdix_allowlist());
            }
        }
        out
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
    use crate::secrets::InMemorySecretStore;

    #[test]
    fn registers_builtin_native_providers_and_persists_toggle_state() {
        let dir = std::env::temp_dir().join(format!("ws_native_reg_{}", uuid::Uuid::new_v4()));
        let secrets = Arc::new(InMemorySecretStore::new());
        let reg = ProviderRegistry::load_or_init(&dir, secrets.clone()).expect("init registry");

        let statuses = reg.list_native_status();
        let ids: Vec<&str> = statuses.iter().map(|s| s.id.as_str()).collect();
        assert!(ids.contains(&"moviebox"));
        assert!(ids.contains(&"fourkhdhub"));
        assert!(ids.contains(&"dramachi"));
        assert!(ids.contains(&"bdix-circleftp"));
        assert!(ids.contains(&"bdix-dhakaflix"));
        let mb_status = statuses.iter().find(|s| s.id == "moviebox").unwrap();
        assert_eq!(mb_status.name, "MovieBox-Compatible API (Custom)");
        assert!(mb_status
            .description
            .contains("not automatically connected to the public MovieBox service"));
        assert_eq!(
            reg.moviebox_provider.name(),
            "MovieBox-Compatible API (Custom)"
        );

        // Default enabled & configured native providers appear in list()
        let active_ids: Vec<String> = reg.list().into_iter().map(|p| p.id).collect();
        assert!(active_ids.contains(&"fourkhdhub".to_string()));
        assert!(active_ids.contains(&"dramachi".to_string()));
        assert!(!active_ids.contains(&"bdix-circleftp".to_string()));
        assert!(!active_ids.contains(&"moviebox".to_string()));

        // Toggle 4KHDHub off and CircleFTP on, verify reload persists
        reg.set_native_enabled("fourkhdhub", false).unwrap();
        reg.set_native_enabled("bdix-circleftp", true).unwrap();

        let reloaded = ProviderRegistry::load_or_init(&dir, secrets).expect("reload registry");
        let reloaded_ids: Vec<String> = reloaded.list().into_iter().map(|p| p.id).collect();
        assert!(!reloaded_ids.contains(&"fourkhdhub".to_string()));
        assert!(reloaded_ids.contains(&"bdix-circleftp".to_string()));
        assert!(reloaded.get("fourkhdhub").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn moviebox_secret_store_config_never_writes_plaintext_secret_to_disk() {
        let dir = std::env::temp_dir().join(format!("ws_mb_secret_{}", uuid::Uuid::new_v4()));
        let secrets = Arc::new(InMemorySecretStore::new());
        let reg = ProviderRegistry::load_or_init(&dir, secrets.clone()).expect("init registry");

        assert!(!reg.get_moviebox_config().configured);
        assert!(reg
            .save_moviebox_config(MovieBoxConfigInput {
                hosts: vec!["http://127.0.0.1:8080".to_string()],
                secret: Some("super-secret-value".to_string()),
                secret_encoding: Some("utf8".to_string()),
                ..Default::default()
            })
            .is_err());
        assert!(reg
            .save_moviebox_config(MovieBoxConfigInput {
                hosts: vec!["https://api.example.com".to_string()],
                secret: Some("not!valid!base64".to_string()),
                secret_encoding: Some("base64".to_string()),
                ..Default::default()
            })
            .is_err());
        assert!(reg
            .save_moviebox_config(MovieBoxConfigInput {
                hosts: vec!["https://api.example.com".to_string()],
                secret: Some("super-secret-value".to_string()),
                secret_encoding: Some("hex".to_string()),
                ..Default::default()
            })
            .is_err());
        assert!(reg
            .save_moviebox_config(MovieBoxConfigInput {
                hosts: vec!["https://api.example.com".to_string()],
                secret: Some("super-secret-value".to_string()),
                secret_encoding: Some("utf8".to_string()),
                client_build_salt: Some("bad\r\nsalt".to_string()),
                ..Default::default()
            })
            .is_err());

        reg.save_moviebox_config(MovieBoxConfigInput {
            hosts: vec!["https://api.example.com".to_string()],
            secret: Some("super-secret-value".to_string()),
            secret_encoding: Some("utf8".to_string()),
            client_build_cert_sha256: Some("aa".repeat(32)),
            client_build_salt: Some("salt-value".to_string()),
            gslb_package_name: Some("com.example.app".to_string()),
            gslb_device_id: Some("bb".repeat(16)),
            app_id: Some("example-app-id".to_string()),
            region: Some("US".to_string()),
            user_agent: Some("CustomAgent/1.0".to_string()),
            stream_user_agent: Some("ExoPlayerLib/2.19.1".to_string()),
            stream_referer: Some("https://ref.example.com".to_string()),
        })
        .expect("save valid moviebox config");

        let status = reg.get_moviebox_config();
        assert!(status.configured);
        assert!(status.has_secret);
        assert_eq!(status.secret_source, "secretStore");
        assert_eq!(status.client_build_cert_sha256, "aa".repeat(32));
        assert_eq!(status.client_build_salt, "salt-value");
        assert_eq!(status.gslb_package_name, "com.example.app");
        assert_eq!(status.gslb_device_id, "bb".repeat(16));
        assert_eq!(status.app_id, "example-app-id");
        assert_eq!(status.region, "US");
        assert_eq!(status.stream_user_agent, "ExoPlayerLib/2.19.1");
        assert_eq!(
            secrets.get_secret(MOVIEBOX_SECRET_KEY).unwrap().as_deref(),
            Some("super-secret-value")
        );

        let disk_json = std::fs::read_to_string(dir.join("native_providers.json")).unwrap();
        assert!(!disk_json.contains("super-secret-value"));

        // Clear restores unconfigured state immediately
        reg.clear_moviebox_config().expect("clear config");
        assert!(!reg.get_moviebox_config().has_secret);
        assert_eq!(secrets.get_secret(MOVIEBOX_SECRET_KEY).unwrap(), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn moviebox_live_save_and_clear_updates_existing_registered_arc() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let dir = std::env::temp_dir().join(format!("ws_mb_live_{}", uuid::Uuid::new_v4()));
        let secrets = Arc::new(InMemorySecretStore::new());
        let reg = ProviderRegistry::load_or_init(&dir, secrets.clone()).expect("init registry");
        reg.set_native_enabled("moviebox", true).expect("enable moviebox");

        reg.save_moviebox_config(MovieBoxConfigInput {
            hosts: vec!["https://a.example.com".to_string()],
            secret: Some("alpha-key".to_string()),
            secret_encoding: Some("utf8".to_string()),
            user_agent: Some("AgentA/1.0".to_string()),
            stream_referer: Some("https://ref-a.example.com".to_string()),
            ..Default::default()
        })
        .expect("save config A");

        let live_arc = reg.get("moviebox").expect("moviebox active");
        let mb_ptr_before = Arc::as_ptr(&reg.moviebox_provider);

        // Reject incompatible encoding change while keeping existing secret.
        assert!(reg
            .save_moviebox_config(MovieBoxConfigInput {
                hosts: vec!["https://a.example.com".to_string()],
                secret_encoding: Some("base64".to_string()),
                ..Default::default()
            })
            .is_err());

        // Save config B with base64 secret, new host, signing salts, UA, and Referer.
        let b64_beta = STANDARD.encode(b"beta-key");
        reg.save_moviebox_config(MovieBoxConfigInput {
            hosts: vec!["https://b.example.com".to_string()],
            secret: Some(b64_beta),
            secret_encoding: Some("base64".to_string()),
            client_build_cert_sha256: Some("cc".repeat(32)),
            client_build_salt: Some("beta-salt".to_string()),
            gslb_package_name: Some("com.example.beta".to_string()),
            gslb_device_id: Some("dd".repeat(16)),
            app_id: Some("beta-app".to_string()),
            region: Some("IN".to_string()),
            user_agent: Some("AgentB/2.0".to_string()),
            stream_user_agent: Some("CustomPlayer/1.0".to_string()),
            stream_referer: Some("https://ref-b.example.com".to_string()),
        })
        .expect("save config B");

        let live_arc_after = reg.get("moviebox").expect("moviebox still active");
        assert!(
            Arc::ptr_eq(&live_arc, &live_arc_after),
            "registry must update the already-registered MovieBox Arc in place"
        );
        assert_eq!(mb_ptr_before, Arc::as_ptr(&reg.moviebox_provider));
        let snap = reg.moviebox_provider.config_snapshot();
        assert_eq!(snap.hosts, vec!["https://b.example.com".to_string()]);
        assert_eq!(snap.signing_secret.as_deref(), Some(b"beta-key".as_slice()));
        assert_eq!(snap.secret_encoding, "base64");
        assert_eq!(snap.client_build_cert_sha256, "cc".repeat(32));
        assert_eq!(snap.client_build_salt, "beta-salt");
        assert_eq!(snap.gslb_package_name, "com.example.beta");
        assert_eq!(snap.gslb_device_id, "dd".repeat(16));
        assert_eq!(snap.app_id, "beta-app");
        assert_eq!(snap.region, "IN");
        assert_eq!(snap.user_agent, "AgentB/2.0");
        assert_eq!(snap.stream_user_agent, "CustomPlayer/1.0");
        assert_eq!(snap.stream_referer, "https://ref-b.example.com");

        // Clearing config updates the existing Arc immediately so search fails.
        reg.clear_moviebox_config().expect("clear moviebox config");
        assert!(!reg.moviebox_provider.config_snapshot().is_configured());
        assert!(live_arc.search("dune").await.is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_native_providers_flat_map_loads_cleanly() {
        let dir = std::env::temp_dir().join(format!("ws_native_legacy_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("native_providers.json"),
            r#"{"fourkhdhub": false, "bdix-circleftp": true}"#,
        )
        .unwrap();
        let secrets = Arc::new(InMemorySecretStore::new());
        let reg = ProviderRegistry::load_or_init(&dir, secrets).expect("init legacy registry");
        let statuses = reg.list_native_status();
        let fkh = statuses.iter().find(|s| s.id == "fourkhdhub").unwrap();
        let cftp = statuses.iter().find(|s| s.id == "bdix-circleftp").unwrap();
        assert!(!fkh.enabled);
        assert!(cftp.enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn toggles_json_rest_provider_enabled_state_and_persists() {
        let dir = std::env::temp_dir().join(format!("ws_json_toggle_{}", uuid::Uuid::new_v4()));
        let secrets = Arc::new(InMemorySecretStore::new());
        let reg = ProviderRegistry::load_or_init(&dir, secrets.clone()).expect("init registry");

        let sample = r#"{
          "version": 1,
          "providers": [
            {
              "id": "demo-rest",
              "name": "Demo REST",
              "enabled": true,
              "kind": "json_rest",
              "hosts": ["https://api.example.com"],
              "endpoints": {
                "search": "/search?q={query}",
                "details": "/details?id={id}",
                "streams": "/streams?id={id}"
              }
            }
          ]
        }"#;
        reg.save_config_json(sample).expect("save sample config");
        assert!(reg.get("demo-rest").is_ok());

        // Disable persists to disk and removes provider from active list while keeping it visible in status.
        let after_disable = reg
            .set_json_provider_enabled("demo-rest", false)
            .expect("disable demo-rest");
        assert_eq!(after_disable.len(), 1);
        assert!(!after_disable[0].enabled);
        assert!(reg.get("demo-rest").is_err());

        let reloaded = ProviderRegistry::load_or_init(&dir, secrets).expect("reload registry");
        let persisted = reloaded.list_json_status().expect("list json status");
        assert_eq!(persisted.len(), 1);
        assert!(!persisted[0].enabled);

        // Re-enable restores provider immediately.
        let after_enable = reloaded
            .set_json_provider_enabled("demo-rest", true)
            .expect("enable demo-rest");
        assert!(after_enable[0].enabled);
        assert!(reloaded.get("demo-rest").is_ok());

        assert!(reloaded.set_json_provider_enabled("missing", false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_native_provider_toggle_returns_error() {
        let dir = std::env::temp_dir().join(format!("ws_native_unknown_{}", uuid::Uuid::new_v4()));
        let secrets = Arc::new(InMemorySecretStore::new());
        let reg = ProviderRegistry::load_or_init(&dir, secrets).expect("init registry");
        assert!(reg.set_native_enabled("does-not-exist", true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_state_omits_secrets_and_restores_non_secret_provider_settings() {
        let dir = std::env::temp_dir().join(format!("ws_backup_state_{}", uuid::Uuid::new_v4()));
        let secrets = Arc::new(InMemorySecretStore::new());
        let reg = ProviderRegistry::load_or_init(&dir, secrets.clone()).expect("init registry");

        let sample = r#"{
          "version": 1,
          "providers": [
            {
              "id": "demo-rest",
              "name": "Demo REST",
              "enabled": false,
              "kind": "json_rest",
              "hosts": ["https://api.example.com"],
              "endpoints": {
                "search": "/search?q={query}",
                "details": "/details?id={id}",
                "streams": "/streams?id={id}"
              }
            }
          ]
        }"#;
        reg.save_config_json(sample).expect("save sample config");
        reg.set_native_enabled("fourkhdhub", false).expect("disable 4khdhub");
        reg.save_moviebox_config(MovieBoxConfigInput {
            hosts: vec!["https://api.example.org".to_string()],
            secret: Some("test-signing-key".to_string()),
            secret_encoding: Some("utf8".to_string()),
            client_build_cert_sha256: Some("12".repeat(32)),
            client_build_salt: Some("backup-salt".to_string()),
            gslb_package_name: Some("com.example.backup".to_string()),
            gslb_device_id: Some("34".repeat(16)),
            app_id: Some("backup-app".to_string()),
            region: Some("GB".to_string()),
            user_agent: Some("CustomAgent/1.0".to_string()),
            stream_user_agent: Some("BackupPlayer/1.0".to_string()),
            stream_referer: Some("https://ref.example.org/".to_string()),
        })
        .expect("save moviebox config");

        let mut exported = reg.export_backup_state();
        let exported_json = serde_json::to_string(&exported).expect("serialize backup");
        assert!(!exported_json.contains("test-signing-key"), "signing secret must never appear in backup");
        assert_eq!(exported.native_enabled.get("fourkhdhub"), Some(&false));
        assert_eq!(exported.json_provider_enabled.get("demo-rest"), Some(&false));
        assert_eq!(
            exported.moviebox_non_secret.as_ref().map(|m| m.user_agent.as_str()),
            Some("CustomAgent/1.0")
        );
        // Inject invalid control character in backup field to verify sanitization.
        if let Some(ref mut mb) = exported.moviebox_non_secret {
            mb.region = "GB\r\nX-Evil: 1".to_string();
        }

        // Restore into a fresh registry that keeps its own secret store entry intact.
        let dir2 = std::env::temp_dir().join(format!("ws_backup_restore_{}", uuid::Uuid::new_v4()));
        let secrets2 = Arc::new(InMemorySecretStore::new());
        secrets2
            .set_secret(MOVIEBOX_SECRET_KEY, "cafebabe")
            .expect("seed existing secret");
        let reg2 = ProviderRegistry::load_or_init(&dir2, secrets2.clone()).expect("init registry 2");
        reg2.save_config_json(&sample.replace("\"enabled\": false", "\"enabled\": true"))
            .expect("save sample config 2");

        let restored = reg2.import_backup_state(&exported).expect("import backup state");
        assert!(restored >= 2);
        assert!(reg2.get("fourkhdhub").is_err());
        assert!(reg2.get("demo-rest").is_err());
        let mb_cfg = reg2.get_moviebox_config();
        assert_eq!(mb_cfg.hosts, vec!["https://api.example.org".to_string()]);
        assert_eq!(mb_cfg.user_agent, "CustomAgent/1.0");
        assert_eq!(mb_cfg.stream_user_agent, "BackupPlayer/1.0");
        assert_eq!(mb_cfg.client_build_cert_sha256, "12".repeat(32));
        assert_eq!(mb_cfg.client_build_salt, "backup-salt");
        assert_eq!(mb_cfg.gslb_package_name, "com.example.backup");
        assert_eq!(mb_cfg.gslb_device_id, "34".repeat(16));
        assert_eq!(mb_cfg.app_id, "backup-app");
        assert_eq!(mb_cfg.region, "");
        assert_eq!(
            secrets2.get_secret(MOVIEBOX_SECRET_KEY).unwrap().as_deref(),
            Some("cafebabe"),
            "backup restore must not overwrite existing secrets"
        );

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn native_provider_endpoint_save_reload_backup_and_clear() {
        let dir = std::env::temp_dir().join(format!("ws_native_ep_{}", uuid::Uuid::new_v4()));
        let secrets = Arc::new(InMemorySecretStore::new());
        let reg = ProviderRegistry::load_or_init(&dir, secrets.clone()).expect("init registry");

        assert!(reg
            .save_native_provider_endpoint("moviebox", "https://api.example.com")
            .is_err());
        assert!(reg
            .save_native_provider_endpoint("unknown", "https://api.example.com")
            .is_err());
        assert!(reg
            .save_native_provider_endpoint("fourkhdhub", "http://mirror.example.com/")
            .is_err());
        assert!(reg
            .save_native_provider_endpoint("fourkhdhub", "https://127.0.0.1/")
            .is_err());
        assert!(reg.save_native_provider_endpoint("fourkhdhub", "   ").is_err());

        let updated = reg
            .save_native_provider_endpoint("fourkhdhub", "https://mirror.example.org")
            .expect("save valid 4khdhub mirror");
        let fkh = updated.iter().find(|s| s.id == "fourkhdhub").unwrap();
        assert_eq!(fkh.config_source, "ui");
        assert_eq!(
            fkh.endpoint_url.as_deref(),
            Some("https://mirror.example.org/")
        );
        assert!(fkh.supports_ui_config);

        // Reloading from disk restores the custom endpoint override.
        let reloaded = ProviderRegistry::load_or_init(&dir, secrets.clone()).expect("reload");
        let fkh_reloaded = reloaded
            .list_native_status()
            .into_iter()
            .find(|s| s.id == "fourkhdhub")
            .unwrap();
        assert_eq!(fkh_reloaded.config_source, "ui");
        assert_eq!(
            fkh_reloaded.endpoint_url.as_deref(),
            Some("https://mirror.example.org/")
        );

        // Backup exports valid endpoint and rejects tampered unsafe URL on import.
        let mut exported = reloaded.export_backup_state();
        assert_eq!(
            exported.native_endpoints.get("fourkhdhub").map(String::as_str),
            Some("https://mirror.example.org/")
        );
        exported
            .native_endpoints
            .insert("dramachi".to_string(), "http://127.0.0.1:8080/".to_string());

        let dir2 = std::env::temp_dir().join(format!("ws_native_ep_bkp_{}", uuid::Uuid::new_v4()));
        let reg2 = ProviderRegistry::load_or_init(&dir2, secrets).expect("init registry 2");
        reg2.import_backup_state(&exported).expect("import backup");
        let statuses2 = reg2.list_native_status();
        let fkh2 = statuses2.iter().find(|s| s.id == "fourkhdhub").unwrap();
        let dram2 = statuses2.iter().find(|s| s.id == "dramachi").unwrap();
        assert_eq!(
            fkh2.endpoint_url.as_deref(),
            Some("https://mirror.example.org/")
        );
        assert_eq!(dram2.config_source, "default");

        // Clearing restores default endpoint.
        let cleared = reloaded
            .clear_native_provider_endpoint("fourkhdhub")
            .expect("clear 4khdhub endpoint");
        let fkh_cleared = cleared.iter().find(|s| s.id == "fourkhdhub").unwrap();
        assert_eq!(fkh_cleared.config_source, "default");
        assert_eq!(fkh_cleared.endpoint_url, fkh_cleared.default_endpoint_url);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }
}
