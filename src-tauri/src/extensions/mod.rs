pub mod dom;
pub mod manager;
pub mod models;
pub mod runtime;
pub mod unpack;

use crate::commands::AppState;
use manager::ExtensionManager;
use models::{
    ExtCatalogEntry, ExtDetail, ExtDomainOverrides, ExtInstalledEntry, ExtNetworkOverrides,
    ExtPrefEntry, ExtRepo, ExtRepoTestResult, ExtSearchPage, ExtVideoSource,
    NuvioPluginHealthEntry, NuvioPluginTestResult,
};
use tauri::State;

pub use manager::ExtensionManager as SharedExtensionManager;

#[tauri::command]
pub async fn ext_add_repo(
    state: State<'_, AppState>,
    url: String,
) -> Result<ExtRepo, String> {
    state.extensions.add_repo(url).await
}

#[tauri::command]
pub fn ext_list_repos(state: State<'_, AppState>) -> Result<Vec<ExtRepo>, String> {
    Ok(state.extensions.list_repos())
}

#[tauri::command]
pub fn ext_remove_repo(state: State<'_, AppState>, url: String) -> Result<(), String> {
    state.extensions.remove_repo(url)
}

#[tauri::command]
pub fn ext_toggle_repo(
    state: State<'_, AppState>,
    url: String,
    enabled: bool,
) -> Result<ExtRepo, String> {
    let updated = state.extensions.toggle_repo(url, enabled)?;
    state.clear_media_caches();
    Ok(updated)
}

#[tauri::command]
pub fn ext_list_installed(state: State<'_, AppState>) -> Result<Vec<ExtInstalledEntry>, String> {
    Ok(state.extensions.list_installed())
}

#[tauri::command]
pub async fn ext_fetch_catalog(
    state: State<'_, AppState>,
) -> Result<Vec<ExtCatalogEntry>, String> {
    state.extensions.fetch_catalog().await
}

#[tauri::command]
pub async fn ext_install(
    state: State<'_, AppState>,
    extension_id: String,
) -> Result<ExtInstalledEntry, String> {
    let res = state.extensions.install(extension_id).await?;
    state.clear_media_caches();
    Ok(res)
}

#[tauri::command]
pub fn ext_uninstall(state: State<'_, AppState>, extension_id: String) -> Result<(), String> {
    state.extensions.uninstall(extension_id)?;
    state.clear_media_caches();
    Ok(())
}

#[tauri::command]
pub async fn ext_search(
    state: State<'_, AppState>,
    extension_id: String,
    query: String,
    page: u32,
) -> Result<ExtSearchPage, String> {
    state.extensions.search(extension_id, query, page).await
}

#[tauri::command]
pub async fn ext_latest(
    state: State<'_, AppState>,
    extension_id: String,
    page: u32,
) -> Result<ExtSearchPage, String> {
    state.extensions.latest(extension_id, page).await
}

#[tauri::command]
pub async fn ext_get_preferences(
    state: State<'_, AppState>,
    extension_id: String,
) -> Result<Vec<ExtPrefEntry>, String> {
    state.extensions.get_preferences(extension_id).await
}

#[tauri::command]
pub fn ext_set_preference(
    state: State<'_, AppState>,
    extension_id: String,
    key: String,
    value: serde_json::Value,
) -> Result<(), String> {
    state.extensions.set_preference(extension_id, key, value)
}

#[tauri::command]
pub async fn ext_get_detail(
    state: State<'_, AppState>,
    extension_id: String,
    url: String,
) -> Result<ExtDetail, String> {
    state.extensions.get_detail(extension_id, url).await
}

#[tauri::command]
pub async fn ext_get_video_list(
    state: State<'_, AppState>,
    extension_id: String,
    episode_url: String,
) -> Result<Vec<ExtVideoSource>, String> {
    state
        .extensions
        .get_video_list(extension_id, episode_url)
        .await
}

#[tauri::command]
pub async fn ext_test_repo(
    state: State<'_, AppState>,
    url: String,
) -> Result<ExtRepoTestResult, String> {
    state.extensions.test_repo(url).await
}

#[tauri::command]
pub fn ext_toggle_enabled(
    state: State<'_, AppState>,
    extension_id: String,
    enabled: bool,
) -> Result<ExtInstalledEntry, String> {
    let res = state.extensions.toggle_enabled(extension_id, enabled)?;
    state.clear_media_caches();
    Ok(res)
}

#[tauri::command]
pub fn ext_rollback(
    state: State<'_, AppState>,
    extension_id: String,
) -> Result<ExtInstalledEntry, String> {
    let res = state.extensions.rollback(extension_id)?;
    state.clear_media_caches();
    Ok(res)
}

#[tauri::command]
pub fn ext_get_network_overrides(
    state: State<'_, AppState>,
    extension_id: String,
) -> Result<ExtNetworkOverrides, String> {
    state.extensions.get_network_overrides(extension_id)
}

#[tauri::command]
pub fn ext_list_nuvio_health(
    state: State<'_, AppState>,
) -> Result<Vec<NuvioPluginHealthEntry>, String> {
    Ok(state.extensions.list_nuvio_health_entries())
}

#[tauri::command]
pub fn ext_reset_nuvio_health(state: State<'_, AppState>) -> Result<(), String> {
    state.extensions.reset_all_nuvio_health();
    state.clear_media_caches();
    Ok(())
}

#[tauri::command]
pub async fn ext_test_nuvio_plugins(
    state: State<'_, AppState>,
    extension_ids: Option<Vec<String>>,
) -> Result<Vec<NuvioPluginTestResult>, String> {
    let results =
        crate::stream_fallback::test_nuvio_plugins(&state.extensions, extension_ids).await;
    state.clear_media_caches();
    Ok(results)
}

#[tauri::command]
pub fn ext_set_network_overrides(
    state: State<'_, AppState>,
    extension_id: String,
    cookie: Option<String>,
    user_agent: Option<String>,
) -> Result<(), String> {
    state
        .extensions
        .set_network_overrides(extension_id, cookie, user_agent)?;
    state.clear_media_caches();
    Ok(())
}

#[tauri::command]
pub fn ext_merge_sync_repos(
    state: State<'_, AppState>,
    repo_urls: Vec<String>,
) -> Result<Vec<ExtRepo>, String> {
    state.extensions.merge_sync_repos(repo_urls)
}

#[tauri::command]
pub fn ext_get_domain_overrides(state: State<'_, AppState>) -> Result<ExtDomainOverrides, String> {
    Ok(state.extensions.get_domain_overrides())
}

#[tauri::command]
pub fn ext_save_domain_overrides(
    state: State<'_, AppState>,
    raw_text: String,
    source_url: Option<String>,
) -> Result<ExtDomainOverrides, String> {
    let saved = state.extensions.save_domain_overrides(&raw_text, source_url)?;
    state.clear_media_caches();
    Ok(saved)
}

#[tauri::command]
pub async fn ext_import_domain_overrides_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<ExtDomainOverrides, String> {
    let saved = state
        .extensions
        .import_domain_overrides_from_url(url)
        .await?;
    state.clear_media_caches();
    Ok(saved)
}

#[tauri::command]
pub fn ext_clear_domain_overrides(
    state: State<'_, AppState>,
) -> Result<ExtDomainOverrides, String> {
    let cleared = state.extensions.clear_domain_overrides()?;
    state.clear_media_caches();
    Ok(cleared)
}

#[allow(dead_code)]
fn _assert_manager_send_sync(_: &ExtensionManager) {}
