mod commands;
mod demo;
mod error;
mod m3u;
mod models;
mod player;
mod providers;
mod proxy;
mod repo;
mod secrets;
mod stremio;
mod storage;
mod tracker;

use commands::{AppState, TtlCache};
use player::embedded::EmbeddedMpvManager;
use player::mpv::WindowsMpvPlayer;
use providers::ProviderRegistry;
use proxy::StreamProxy;
use secrets::{create_secret_store, SecretStore};
use std::sync::Arc;
use storage::Database;
use tauri::Manager;
use tracker::simkl::SimklProvider;
use tracker::TrackerProvider;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("Failed to resolve app_data_dir: {e}"))?;
            let db = Database::open(&app_data_dir)
                .map_err(|e| format!("Failed to open WinStream database: {e}"))?;
            let secrets: Arc<dyn SecretStore> = create_secret_store(&app_data_dir);
            let player = Arc::new(WindowsMpvPlayer);
            let embedded = Arc::new(EmbeddedMpvManager::new());
            let simkl = Arc::new(SimklProvider::new(
                db.clone(),
                secrets,
                Some(app.handle().clone()),
            ));
            let proxy = Arc::new(StreamProxy::new());
            let providers = Arc::new(
                ProviderRegistry::load_or_init(&app_data_dir)
                    .map_err(|e| format!("Failed to initialize WinStream providers: {e}"))?,
            );

            let auto_sync = db.get_settings().map(|s| s.auto_sync_simkl).unwrap_or(true);
            if auto_sync {
                let simkl_bg = simkl.clone();
                tauri::async_runtime::spawn(async move {
                    if let Ok(status) = simkl_bg.account_status().await {
                        if status.connected {
                            let _ = simkl_bg.sync_lists().await;
                        }
                    }
                });
            }

            #[cfg(desktop)]
            if let Some(main_win) = app.get_webview_window("main") {
                let app_handle = app.handle().clone();
                let emb_clone = embedded.clone();
                main_win.on_window_event(move |event| match event {
                    tauri::WindowEvent::Moved(_)
                    | tauri::WindowEvent::Resized(_)
                    | tauri::WindowEvent::ScaleFactorChanged { .. }
                    | tauri::WindowEvent::Focused(true) => {
                        emb_clone.sync_bounds(&app_handle);
                    }
                    tauri::WindowEvent::CloseRequested { .. }
                    | tauri::WindowEvent::Destroyed => {
                        emb_clone.stop_sync(&app_handle);
                    }
                    _ => {}
                });
            }

            app.manage(AppState {
                db,
                player,
                embedded,
                simkl,
                proxy,
                providers,
                detail_cache: Arc::new(TtlCache::new(std::time::Duration::from_secs(600), 128)),
                stream_cache: Arc::new(TtlCache::new(std::time::Duration::from_secs(300), 128)),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap_state,
            commands::query_catalog,
            commands::get_media_detail,
            commands::resolve_media_streams,
            commands::add_repo_from_url,
            commands::add_repo_from_json,
            commands::toggle_repo,
            commands::refresh_repo,
            commands::remove_repo,
            commands::restore_demo_repo,
            commands::check_mpv_status,
            commands::launch_mpv,
            commands::toggle_favorite,
            commands::remove_history_entry,
            commands::clear_watch_history,
            commands::update_settings,
            commands::get_library_snapshot,
            commands::simkl_start_pin_auth,
            commands::simkl_poll_pin_auth,
            commands::simkl_disconnect,
            commands::simkl_sync_now,
            commands::simkl_update_list_status,
            commands::export_repos_backup,
            commands::create_stream_proxy,
            commands::record_playback_start,
            commands::report_playback_progress,
            commands::embedded_mpv_start,
            commands::embedded_mpv_command,
            commands::embedded_mpv_get_state,
            commands::embedded_mpv_toggle_fullscreen,
            commands::embedded_mpv_stop,
            commands::embedded_mpv_handoff_external,
            commands::enrich_catalog_languages,
            commands::list_providers,
            commands::get_providers_config_path,
            commands::get_providers_config_json,
            commands::save_providers_config,
            commands::reload_providers,
            commands::search_media,
            commands::get_media_details,
            commands::get_streams,
            commands::get_provider_feed,
            commands::play_stream,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WinStream");
}
