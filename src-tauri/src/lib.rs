mod commands;
mod diagnostics;
mod downloads;
mod enrichment;
mod error;
mod extensions;
mod m3u;
mod models;
mod player;
mod providers;
mod proxy;
mod repo;
mod secrets;
mod stream_fallback;
mod stremio;
mod storage;
mod sync;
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
            if let Ok(settings) = db.get_settings() {
                providers::native::set_global_dns_mode(settings.dns_mode);
            }
            let secrets: Arc<dyn SecretStore> = create_secret_store(&app_data_dir);
            let player = Arc::new(WindowsMpvPlayer);
            let embedded = Arc::new(EmbeddedMpvManager::new());
            let simkl = Arc::new(SimklProvider::new(
                db.clone(),
                secrets.clone(),
                Some(app.handle().clone()),
            ));
            let proxy = Arc::new(StreamProxy::new());
            let providers = Arc::new(
                ProviderRegistry::load_or_init(&app_data_dir, secrets.clone())
                    .map_err(|e| format!("Failed to initialize WinStream providers: {e}"))?,
            );
            let extensions = Arc::new(
                extensions::SharedExtensionManager::new(&app_data_dir)
                    .map_err(|e| format!("Failed to initialize WinStream extensions: {e}"))?,
            );
            extensions.attach_database(db.clone());
            let downloads = downloads::DownloadManager::new();
            downloads::recover_interrupted_downloads(&db);
            diagnostics::log_info("startup", format!("WinStream v{} initialized", env!("CARGO_PKG_VERSION")));

            let detail_cache = Arc::new(TtlCache::new(std::time::Duration::from_secs(600), 128));
            let stream_cache = Arc::new(TtlCache::new(std::time::Duration::from_secs(300), 128));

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

            {
                let seed_db = db.clone();
                let seed_detail = detail_cache.clone();
                let seed_stream = stream_cache.clone();
                let seed_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    commands::seed_default_catalog_if_needed(
                        seed_db,
                        seed_detail,
                        seed_stream,
                        seed_handle,
                    )
                    .await;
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
                secrets,
                player,
                embedded,
                simkl,
                proxy,
                providers,
                extensions,
                downloads,
                detail_cache,
                stream_cache,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap_state,
            commands::query_catalog,
            commands::search_stremio_catalogs,
            commands::get_media_detail,
            commands::resolve_media_streams,
            commands::resolve_cross_source_streams,
            commands::add_repo_from_url,
            commands::add_repo_from_json,
            commands::toggle_repo,
            commands::refresh_repo,
            commands::remove_repo,
            commands::load_default_catalog,
            commands::check_mpv_status,
            commands::launch_mpv,
            commands::toggle_favorite,
            commands::list_history,
            commands::remove_history_entry,
            commands::clear_watch_history,
            commands::update_settings,
            commands::test_dns_mode,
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
            commands::embedded_mpv_sync_bounds,
            commands::embedded_mpv_stop,
            commands::embedded_mpv_handoff_external,
            commands::enrich_catalog_languages,
            commands::list_providers,
            commands::list_json_providers,
            commands::toggle_json_provider,
            commands::list_native_providers,
            commands::toggle_native_provider,
            commands::save_native_provider_endpoint,
            commands::clear_native_provider_endpoint,
            commands::get_moviebox_config,
            commands::save_moviebox_config,
            commands::clear_moviebox_config,
            commands::get_providers_config_path,
            commands::get_providers_config_json,
            commands::save_providers_config,
            commands::reload_providers,
            commands::search_media,
            commands::get_media_details,
            commands::get_streams,
            commands::get_provider_feed,
            commands::play_stream,
            commands::save_temp_subtitle_file,
            commands::clear_metadata_cache,
            commands::export_full_backup,
            commands::import_full_backup,
            commands::mark_episode_watched,
            diagnostics::get_recent_logs,
            diagnostics::clear_recent_logs,
            diagnostics::export_diagnostics_report,
            diagnostics::test_provider_health,
            diagnostics::check_for_updates,
            enrichment::enrich_title_metadata,
            enrichment::get_tmdb_config_status,
            enrichment::save_tmdb_api_key,
            enrichment::clear_tmdb_api_key,
            enrichment::test_tmdb_api_key,
            enrichment::fetch_skip_times,
            enrichment::resolve_skip_intervals,
            enrichment::fetch_online_subtitles,
            enrichment::probe_stream_health,
            downloads::list_downloads,
            downloads::start_download,
            downloads::pause_download,
            downloads::resume_download,
            downloads::delete_download,
            downloads::get_local_stream_url,
            sync::sync_get_session,
            sync::sync_logout,
            sync::sync_auth,
            sync::sync_get_profiles,
            sync::sync_upsert_profile,
            sync::sync_playlists,
            sync::sync_progress,
            sync::db_list_synced_playlists,
            sync::db_upsert_synced_playlists,
            sync::db_list_sync_profiles,
            sync::db_replace_sync_profiles,
            extensions::ext_add_repo,
            extensions::ext_list_repos,
            extensions::ext_toggle_repo,
            extensions::ext_remove_repo,
            extensions::ext_list_installed,
            extensions::ext_fetch_catalog,
            extensions::ext_install,
            extensions::ext_uninstall,
            extensions::ext_search,
            extensions::ext_latest,
            extensions::ext_get_preferences,
            extensions::ext_set_preference,
            extensions::ext_get_detail,
            extensions::ext_get_video_list,
            extensions::ext_test_repo,
            extensions::ext_toggle_enabled,
            extensions::ext_rollback,
            extensions::ext_get_network_overrides,
            extensions::ext_set_network_overrides,
            extensions::ext_get_domain_overrides,
            extensions::ext_save_domain_overrides,
            extensions::ext_import_domain_overrides_url,
            extensions::ext_clear_domain_overrides,
            extensions::ext_merge_sync_repos,
            extensions::ext_list_nuvio_health,
            extensions::ext_reset_nuvio_health,
            extensions::ext_test_nuvio_plugins,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WinStream");
}
