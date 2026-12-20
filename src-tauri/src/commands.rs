use crate::error::AppError;
use crate::m3u::{is_m3u_content, parse_m3u_to_repository};
use crate::models::{
    AppSettings, AppSettingsPatch, BootstrapState, CatalogPage, EmbeddedMpvCommand,
    EmbeddedMpvSnapshot, EmbeddedMpvStartPayload, ExternalIds, LanguageScanProgressEvent,
    LanguageScanSummary, LaunchResult, LibrarySnapshot, MediaCategory, MediaDetail, MpvStatus,
    PlayRequest, PlaybackProgressReport, PluginRepository, RepositorySummary, ResolvedStreamsResult,
    SimklAuthPollResult, SimklPinChallenge, SimklStatus, SimklSyncSummary, WatchHistoryEntry,
};
use crate::player::embedded::EmbeddedMpvManager;
use crate::player::PlayerBackend;
use crate::proxy::StreamProxy;
use crate::repo::{fetch_remote_repo_json, validate_http_url};
use crate::stremio::{
    enrich_item_language_from_metadata, extract_audio_languages_from_source_label,
    extract_audio_languages_from_title_or_label, fetch_stremio_addon,
    fetch_stremio_addon_with_stats, is_cloudstream_repo, is_stremio_manifest,
    map_category_to_stremio_type, normalize_stremio_url, resolve_stremio_meta,
    resolve_stremio_streams_with_fallback,
};
use crate::storage::Database;
use crate::tracker::simkl::SimklProvider;
use crate::tracker::{ScrobbleAction, ScrobbleEvent, TrackerProvider};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

pub struct AppState {
    pub db: Database,
    pub player: Arc<dyn PlayerBackend>,
    pub embedded: Arc<EmbeddedMpvManager>,
    pub simkl: Arc<SimklProvider>,
    pub proxy: Arc<StreamProxy>,
}

#[tauri::command]
pub async fn get_bootstrap_state(state: State<'_, AppState>) -> Result<BootstrapState, AppError> {
    let repositories = state.db.list_repositories()?;
    let catalog = state.db.query_catalog("", "all", 3000, 0)?.items;
    let history = state.db.list_history(200)?;
    let library = state.db.get_library_snapshot()?;
    let settings = state.db.get_settings()?;
    let custom_path = if settings.custom_mpv_path.trim().is_empty() {
        None
    } else {
        Some(settings.custom_mpv_path.as_str())
    };
    let mpv_status = state.player.check_status(custom_path);
    let simkl_status = state.simkl.account_status().await?;
    let diagnostics = state.db.get_diagnostics()?;

    Ok(BootstrapState {
        repositories,
        catalog,
        history,
        library,
        settings,
        mpv_status,
        simkl_status,
        diagnostics,
    })
}

#[tauri::command]
pub fn query_catalog(
    state: State<'_, AppState>,
    query: String,
    category: String,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<CatalogPage, AppError> {
    state
        .db
        .query_catalog(&query, &category, limit.unwrap_or(3000), offset.unwrap_or(0))
}

#[tauri::command]
pub async fn get_media_detail(
    state: State<'_, AppState>,
    plugin_id: String,
    item_id: String,
) -> Result<MediaDetail, AppError> {
    let mut detail = state.db.get_media_detail(&plugin_id, &item_id)?;
    let source_type = state.db.get_repo_source_type(&plugin_id)?;
    let stremio_addons = state.db.list_enabled_stremio_manifests()?;
    let mut discovered_audio = extract_audio_languages_from_title_or_label(&detail.item.title);

    if source_type.as_deref() == Some("stremio") && !stremio_addons.is_empty() {
        let initial_type = detail
            .item
            .stremio_type
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| map_category_to_stremio_type(detail.item.category).to_string());
        let mut effective_type = initial_type.clone();
        let mut single_video_id: Option<String> = None;

        if let Some(meta) =
            resolve_stremio_meta(&stremio_addons, &plugin_id, &initial_type, &item_id).await
        {
            effective_type = meta
                .resolved_type
                .filter(|s| !s.trim().is_empty())
                .or_else(|| meta.meta_type.filter(|s| !s.trim().is_empty()))
                .unwrap_or(effective_type);
            if detail.item.stremio_type.as_deref() != Some(effective_type.as_str()) {
                let _ = state
                    .db
                    .update_media_stremio_type(&plugin_id, &item_id, &effective_type);
                detail.item.stremio_type = Some(effective_type.clone());
            }
            if detail.item.description.is_none() {
                detail.item.description = meta.description;
            }
            if detail.item.poster_url.is_none() {
                detail.item.poster_url = meta.poster_url;
            }
            if detail.item.year.is_none() {
                detail.item.year = meta.year;
            }
            if detail.item.external_ids.imdb_id.is_none() && meta.imdb_id.is_some() {
                detail.item.external_ids.imdb_id = meta.imdb_id;
            }
            discovered_audio.extend(meta.audio_languages);
            single_video_id = meta.single_video_id;

            if detail.seasons.is_empty() && !meta.seasons.is_empty() {
                let progress_map = state.db.get_episode_progress_map(&plugin_id, &item_id)?;
                let mut seasons = meta.seasons;
                for s in &mut seasons {
                    for ep in &mut s.episodes {
                        if let Some(&(pos, dur, comp)) = progress_map.get(&ep.episode_key) {
                            ep.position_secs = pos;
                            ep.duration_secs = dur;
                            ep.completed = comp;
                        }
                    }
                }
                detail.seasons = seasons;
                if effective_type.eq_ignore_ascii_case("series")
                    || detail.item.category == MediaCategory::Movies
                {
                    detail.item.category = MediaCategory::Series;
                }
            }
        }

        detail.stremio_type = Some(effective_type.clone());

        if detail.seasons.is_empty() && detail.sources.is_empty() {
            let target_id = single_video_id.as_deref().unwrap_or(&item_id);
            let (mut sources, _) =
                resolve_stremio_streams_with_fallback(&stremio_addons, &effective_type, target_id)
                    .await;
            if sources.is_empty() && target_id != item_id {
                let (fallback_sources, _) =
                    resolve_stremio_streams_with_fallback(&stremio_addons, &effective_type, &item_id)
                        .await;
                sources = fallback_sources;
            }
            if sources.is_empty() {
                if let Some(tt_id) = detail
                    .item
                    .external_ids
                    .imdb_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| s.starts_with("tt") && *s != target_id && *s != item_id)
                {
                    let (imdb_sources, _) =
                        resolve_stremio_streams_with_fallback(&stremio_addons, &effective_type, tt_id)
                            .await;
                    sources = imdb_sources;
                }
            }
            detail.sources = sources;
        }
    }

    for src in &detail.sources {
        discovered_audio.extend(extract_audio_languages_from_source_label(&src.label));
    }
    if !discovered_audio.is_empty() {
        if let Ok(merged) =
            state
                .db
                .update_media_audio_languages(&plugin_id, &item_id, &discovered_audio)
        {
            detail.item.audio_languages = merged;
        }
    }

    Ok(detail)
}

#[tauri::command]
pub async fn resolve_media_streams(
    state: State<'_, AppState>,
    plugin_id: String,
    item_id: String,
    category: MediaCategory,
    stremio_video_id: Option<String>,
    stremio_type: Option<String>,
) -> Result<ResolvedStreamsResult, AppError> {
    let detail = state.db.get_media_detail(&plugin_id, &item_id)?;
    if stremio_video_id.is_none() && category != MediaCategory::Series && !detail.sources.is_empty() {
        return Ok(ResolvedStreamsResult {
            sources: detail.sources,
            skipped_p2p_count: 0,
        });
    }

    let addons = state.db.list_enabled_stremio_manifests()?;
    if addons.is_empty() {
        return Ok(ResolvedStreamsResult {
            sources: Vec::new(),
            skipped_p2p_count: 0,
        });
    }

    let target_id = stremio_video_id.as_deref().unwrap_or(&item_id);
    let primary_type = stremio_type
        .as_deref()
        .or(detail.item.stremio_type.as_deref())
        .unwrap_or_else(|| map_category_to_stremio_type(category));

    let (mut sources, mut skipped_p2p_count) =
        resolve_stremio_streams_with_fallback(&addons, primary_type, target_id).await;

    if stremio_video_id.is_none() && sources.is_empty() && skipped_p2p_count == 0 {
        if let Some(tt_id) = detail
            .item
            .external_ids
            .imdb_id
            .as_deref()
            .map(str::trim)
            .filter(|s| s.starts_with("tt") && *s != target_id)
        {
            let (imdb_sources, imdb_skipped) =
                resolve_stremio_streams_with_fallback(&addons, primary_type, tt_id).await;
            sources = imdb_sources;
            skipped_p2p_count = imdb_skipped;
        }
    }

    Ok(ResolvedStreamsResult {
        sources,
        skipped_p2p_count,
    })
}

async fn parse_ingested_source(
    raw_text: &str,
    source_url: Option<&str>,
    track_completeness: bool,
) -> Result<(PluginRepository, String, String, bool), AppError> {
    if is_m3u_content(raw_text) {
        let repo = parse_m3u_to_repository(raw_text, source_url, None)?;
        let stype = "m3u".to_string();
        let raw_json = serde_json::to_string(&repo)?;
        return Ok((repo, stype, raw_json, true));
    }

    let val: serde_json::Value = serde_json::from_str(raw_text)?;
    if is_cloudstream_repo(&val) {
        return Err(AppError::RepoValidationFailed {
            message: "This is a CloudStream Android repository (.cs3/.dex Android bytecode), which cannot run natively on Windows without Android emulation. WinStream supports Stremio Addons (manifest.json / stremio://), M3U/M3U8 playlists, and WinStream JSON (repoVersion: 1).".to_string(),
        });
    }

    if is_stremio_manifest(&val) {
        let Some(url) = source_url else {
            return Err(AppError::RepoValidationFailed {
                message: "Stremio addons must be added using their Remote URL (manifest.json or stremio://) so WinStream can fetch catalogs and streams.".to_string(),
            });
        };
        if track_completeness {
            let outcome = fetch_stremio_addon_with_stats(url, raw_text).await?;
            let prune_missing = outcome.total_targets > 0
                && outcome.succeeded_targets == outcome.total_targets
                && !outcome.repo.items.is_empty();
            return Ok((
                outcome.repo,
                "stremio".to_string(),
                raw_text.to_string(),
                prune_missing,
            ));
        }
        let repo = fetch_stremio_addon(url, raw_text).await?;
        return Ok((repo, "stremio".to_string(), raw_text.to_string(), true));
    }

    let repo: PluginRepository = serde_json::from_value(val)?;
    let stype = if source_url.is_some() { "remote" } else { "local" };
    Ok((repo, stype.to_string(), raw_text.to_string(), true))
}

#[tauri::command]
pub async fn add_repo_from_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<RepositorySummary, AppError> {
    let normalized_url = normalize_stremio_url(&url);
    let raw_text = fetch_remote_repo_json(&normalized_url).await?;
    let (repo, source_type, stored_raw, _) =
        parse_ingested_source(&raw_text, Some(&normalized_url), false).await?;
    state
        .db
        .add_parsed_repository(&repo, &source_type, Some(normalized_url), &stored_raw)
}

#[tauri::command]
pub async fn add_repo_from_json(
    state: State<'_, AppState>,
    raw_json: String,
) -> Result<RepositorySummary, AppError> {
    let (repo, source_type, stored_raw, _) =
        parse_ingested_source(&raw_json, None, false).await?;
    state
        .db
        .add_parsed_repository(&repo, &source_type, None, &stored_raw)
}

#[tauri::command]
pub fn toggle_repo(
    state: State<'_, AppState>,
    repo_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    state.db.toggle_repo(&repo_id, enabled)
}

#[tauri::command]
pub async fn refresh_repo(
    state: State<'_, AppState>,
    repo_id: String,
) -> Result<RepositorySummary, AppError> {
    let url = state
        .db
        .get_repository_url(&repo_id)?
        .ok_or_else(|| AppError::RepoFetchFailed {
            url: String::new(),
            message: "Only remote URL repositories can be refreshed".to_string(),
        })?;
    let normalized_url = normalize_stremio_url(&url);
    let raw_text = fetch_remote_repo_json(&normalized_url).await?;
    let (repo, source_type, stored_raw, prune_missing) =
        parse_ingested_source(&raw_text, Some(&normalized_url), true).await?;
    state.db.refresh_parsed_repository_with_options(
        &repo_id,
        &repo,
        &source_type,
        Some(normalized_url),
        &stored_raw,
        prune_missing,
    )
}

#[tauri::command]
pub fn remove_repo(state: State<'_, AppState>, repo_id: String) -> Result<(), AppError> {
    state.db.remove_repo(&repo_id)
}

#[tauri::command]
pub fn restore_demo_repo(state: State<'_, AppState>) -> Result<RepositorySummary, AppError> {
    state.db.restore_demo_repo()
}

#[tauri::command]
pub fn check_mpv_status(
    state: State<'_, AppState>,
    custom_path: Option<String>,
) -> Result<MpvStatus, AppError> {
    let settings = state.db.get_settings()?;
    let target = custom_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            if settings.custom_mpv_path.trim().is_empty() {
                None
            } else {
                Some(settings.custom_mpv_path.as_str())
            }
        });
    Ok(state.player.check_status(target))
}

#[tauri::command]
pub fn launch_mpv(
    app: AppHandle,
    state: State<'_, AppState>,
    request: PlayRequest,
) -> Result<LaunchResult, AppError> {
    let tracker: Arc<dyn TrackerProvider> = state.simkl.clone();
    state
        .player
        .launch(request, state.db.clone(), tracker, Some(app))
}

#[tauri::command]
pub fn toggle_favorite(
    state: State<'_, AppState>,
    plugin_id: String,
    item_id: String,
) -> Result<bool, AppError> {
    state.db.toggle_favorite(&plugin_id, &item_id)
}

#[tauri::command]
pub fn remove_history_entry(state: State<'_, AppState>, history_id: String) -> Result<(), AppError> {
    state.db.remove_history_entry(&history_id)
}

#[tauri::command]
pub fn clear_watch_history(state: State<'_, AppState>) -> Result<(), AppError> {
    state.db.clear_watch_history()
}

#[tauri::command]
pub fn update_settings(
    state: State<'_, AppState>,
    patch: AppSettingsPatch,
) -> Result<AppSettings, AppError> {
    state.db.update_settings(patch)
}

#[tauri::command]
pub fn get_library_snapshot(state: State<'_, AppState>) -> Result<LibrarySnapshot, AppError> {
    state.db.get_library_snapshot()
}

#[tauri::command]
pub async fn simkl_start_pin_auth(
    state: State<'_, AppState>,
) -> Result<SimklPinChallenge, AppError> {
    state.simkl.start_pin_auth().await
}

#[tauri::command]
pub async fn simkl_poll_pin_auth(
    state: State<'_, AppState>,
    device_code: String,
) -> Result<SimklAuthPollResult, AppError> {
    state.simkl.poll_pin_auth(&device_code).await
}

#[tauri::command]
pub async fn simkl_disconnect(state: State<'_, AppState>) -> Result<(), AppError> {
    state.simkl.disconnect().await
}

#[tauri::command]
pub async fn simkl_sync_now(state: State<'_, AppState>) -> Result<SimklSyncSummary, AppError> {
    state.simkl.sync_lists().await
}

#[tauri::command]
pub async fn simkl_update_list_status(
    state: State<'_, AppState>,
    ids: ExternalIds,
    title: String,
    year: Option<i32>,
    category: MediaCategory,
    status: SimklStatus,
) -> Result<(), AppError> {
    state
        .simkl
        .update_status(&ids, &title, year, category, status)
        .await
}

#[tauri::command]
pub fn export_repos_backup(state: State<'_, AppState>) -> Result<String, AppError> {
    state.db.export_repos_backup()
}

#[tauri::command]
pub async fn create_stream_proxy(
    state: State<'_, AppState>,
    url: String,
    headers: Option<HashMap<String, String>>,
    convert_srt: Option<bool>,
) -> Result<String, AppError> {
    state
        .proxy
        .register_stream(&url, headers.as_ref(), convert_srt.unwrap_or(false))
        .await
}

#[tauri::command]
pub fn record_playback_start(
    state: State<'_, AppState>,
    request: PlayRequest,
) -> Result<WatchHistoryEntry, AppError> {
    validate_http_url(&request.stream_url, "streamUrl")
        .map_err(|reason| AppError::InvalidStreamUrl { reason })?;

    let resume_secs = request.resume_secs.filter(|&s| s >= 10.0).unwrap_or(0.0);
    let entry = state.db.record_history_launch(
        &request.plugin_id,
        &request.item_id,
        request.episode_key.as_deref(),
        &request.title,
        request.episode_title.as_deref(),
        &request.stream_url,
        request.stream_type,
        &request.quality,
        request.category,
        request.poster_url.as_deref(),
        resume_secs,
    )?;

    let tracker: Arc<dyn TrackerProvider> = state.simkl.clone();
    let title = request.title;
    let category = request.category;
    let season_number = request.season_number;
    let episode_number = request.episode_number;
    let external_ids = request.external_ids;
    tauri::async_runtime::spawn(async move {
        let _ = tracker
            .scrobble(ScrobbleEvent {
                action: ScrobbleAction::Start,
                title,
                category,
                season_number,
                episode_number,
                progress_pct: 0.0,
                external_ids,
                completed: false,
            })
            .await;
    });

    Ok(entry)
}

#[tauri::command]
pub fn report_playback_progress(
    state: State<'_, AppState>,
    report: PlaybackProgressReport,
) -> Result<bool, AppError> {
    let threshold = state.db.get_settings()?.scrobble_threshold as f64;
    let pct = if report.duration_secs > 0.0 {
        ((report.position_secs / report.duration_secs) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let completed = report.ended || (report.duration_secs > 0.0 && pct >= threshold);

    state.db.update_watch_progress(
        &report.plugin_id,
        &report.item_id,
        report.episode_key.as_deref(),
        report.position_secs,
        report.duration_secs,
        completed,
    )?;

    let action = if report.ended {
        Some(ScrobbleAction::Stop)
    } else {
        report.paused.map(|p| {
            if p {
                ScrobbleAction::Pause
            } else {
                ScrobbleAction::Start
            }
        })
    };

    if let Some(scrobble_action) = action {
        let tracker: Arc<dyn TrackerProvider> = state.simkl.clone();
        tauri::async_runtime::spawn(async move {
            let _ = tracker
                .scrobble(ScrobbleEvent {
                    action: scrobble_action,
                    title: report.title,
                    category: report.category,
                    season_number: report.season_number,
                    episode_number: report.episode_number,
                    progress_pct: pct,
                    external_ids: report.external_ids,
                    completed,
                })
                .await;
        });
    }

    Ok(completed)
}

#[tauri::command]
pub async fn embedded_mpv_start(
    app: AppHandle,
    state: State<'_, AppState>,
    payload: EmbeddedMpvStartPayload,
) -> Result<EmbeddedMpvSnapshot, AppError> {
    let tracker: Arc<dyn TrackerProvider> = state.simkl.clone();
    state
        .embedded
        .start(app, payload, state.db.clone(), tracker)
        .await
}

#[tauri::command]
pub fn embedded_mpv_command(
    state: State<'_, AppState>,
    command: EmbeddedMpvCommand,
) -> Result<(), AppError> {
    state.embedded.send_command(command)
}

#[tauri::command]
pub fn embedded_mpv_get_state(
    state: State<'_, AppState>,
) -> Result<Option<EmbeddedMpvSnapshot>, AppError> {
    Ok(state.embedded.get_state())
}

#[tauri::command]
pub fn embedded_mpv_toggle_fullscreen(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, AppError> {
    state.embedded.toggle_fullscreen(&app)
}

#[tauri::command]
pub async fn embedded_mpv_stop(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<f64, AppError> {
    let tracker: Arc<dyn TrackerProvider> = state.simkl.clone();
    state.embedded.stop(&app, &state.db, &tracker).await
}

#[tauri::command]
pub async fn embedded_mpv_handoff_external(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LaunchResult, AppError> {
    let tracker: Arc<dyn TrackerProvider> = state.simkl.clone();
    state
        .embedded
        .handoff_external(&app, &state.db, &tracker)
        .await
}

#[tauri::command]
pub async fn enrich_catalog_languages(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LanguageScanSummary, AppError> {
    let untagged = state.db.list_untagged_catalog_items()?;
    let total = untagged.len();
    let _ = app.emit(
        "catalog://language-scan-progress",
        LanguageScanProgressEvent {
            scanned: 0,
            total,
            enriched: 0,
            done: total == 0,
        },
    );
    if total == 0 {
        return Ok(LanguageScanSummary {
            scanned: 0,
            enriched: 0,
            remaining_untagged: 0,
        });
    }

    let addons = Arc::new(state.db.list_enabled_stremio_manifests()?);
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .user_agent(concat!("WinStream/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let sem = Arc::new(tokio::sync::Semaphore::new(6));
    let mut join_set = tokio::task::JoinSet::new();

    for item in untagged {
        let sem_clone = sem.clone();
        let http_clone = http.clone();
        let addons_clone = addons.clone();
        join_set.spawn(async move {
            let Ok(_permit) = sem_clone.acquire_owned().await else {
                return (item.plugin_id, item.item_id, Vec::new(), None);
            };
            let (langs, imdb_opt) =
                enrich_item_language_from_metadata(&http_clone, &addons_clone, &item).await;
            (item.plugin_id, item.item_id, langs, imdb_opt)
        });
    }

    let mut scanned = 0usize;
    let mut enriched = 0usize;

    while let Some(res) = join_set.join_next().await {
        scanned += 1;
        if let Ok((plugin_id, item_id, langs, imdb_opt)) = res {
            if !langs.is_empty() {
                if let Ok(merged) = state.db.update_media_enrichment(
                    &plugin_id,
                    &item_id,
                    &langs,
                    imdb_opt.as_deref(),
                ) {
                    if !merged.is_empty() {
                        enriched += 1;
                    }
                }
            }
        }
        if scanned % 3 == 0 || scanned == total {
            let _ = app.emit(
                "catalog://language-scan-progress",
                LanguageScanProgressEvent {
                    scanned,
                    total,
                    enriched,
                    done: scanned == total,
                },
            );
        }
    }

    let remaining_untagged = state
        .db
        .list_untagged_catalog_items()
        .map(|items| items.len())
        .unwrap_or(0);

    Ok(LanguageScanSummary {
        scanned,
        enriched,
        remaining_untagged,
    })
}
