use crate::error::AppError;
use crate::m3u::{is_m3u_content, parse_m3u_to_repository};
use crate::models::{
    AppSettings, AppSettingsPatch, BootstrapState, CatalogItem, CatalogPage, ClearCacheSummary,
    EmbeddedMpvCommand, EmbeddedMpvSnapshot, EmbeddedMpvStartPayload, ExternalIds,
    LanguageScanProgressEvent, LanguageScanSummary, LaunchResult, LibrarySnapshot, MediaCategory,
    MediaDetail, MpvStatus, PlayRequest, PlaybackProgressReport, PluginRepository,
    RepositorySummary, ResolvedStreamsResult, SimklAuthPollResult, SimklPinChallenge, SimklStatus,
    SimklSyncSummary, StreamSource, WatchHistoryEntry,
};
use crate::player::embedded::EmbeddedMpvManager;
use crate::player::stream_dispatch::dispatch_play_stream;
use crate::player::PlayerBackend;
use crate::providers::{
    JsonProviderStatus, MovieBoxConfigStatus, NativeProviderStatus, PlayStreamResult,
    ProviderInfo, ProviderMediaDetails, ProviderMediaItem, ProviderRegistry, ProviderStreamSource,
};
use crate::proxy::StreamProxy;
use crate::repo::{fetch_remote_repo_json, validate_http_url};
use crate::secrets::SecretStore;
use crate::stream_fallback::fallback_resolve_streams;
use crate::stremio::{
    any_addon_declares_stream_resource, enrich_item_language_from_metadata,
    extract_audio_languages_from_source_label, extract_audio_languages_from_title_or_label,
    fetch_stremio_addon, fetch_stremio_addon_with_stats, is_cloudstream_repo, is_stremio_manifest,
    is_stremio_unconfigured, map_category_to_stremio_type, normalize_stremio_url,
    resolve_stremio_meta, resolve_stremio_streams_and_subs_with_timeout,
    resolve_stremio_streams_with_fallback,
};
use crate::storage::Database;
use crate::tracker::simkl::SimklProvider;
use crate::tracker::{ScrobbleAction, ScrobbleEvent, TrackerProvider};
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

struct CachedEntry<V> {
    value: V,
    inserted_at: Instant,
}

pub struct TtlCache<K, V> {
    ttl: Duration,
    max_entries: usize,
    entries: RwLock<HashMap<K, CachedEntry<V>>>,
}

impl<K: Eq + Hash + Clone, V: Clone> TtlCache<K, V> {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            ttl,
            max_entries: max_entries.max(1),
            entries: RwLock::new(HashMap::new()),
        }
    }

    pub fn get(&self, key: &K) -> Option<V> {
        let guard = self.entries.read().ok()?;
        let entry = guard.get(key)?;
        if entry.inserted_at.elapsed() <= self.ttl {
            Some(entry.value.clone())
        } else {
            None
        }
    }

    pub fn insert(&self, key: K, value: V) {
        let Ok(mut guard) = self.entries.write() else {
            return;
        };
        if guard.len() >= self.max_entries && !guard.contains_key(&key) {
            let now = Instant::now();
            guard.retain(|_, v| now.duration_since(v.inserted_at) <= self.ttl);
            if guard.len() >= self.max_entries {
                if let Some(oldest_key) = guard
                    .iter()
                    .min_by_key(|(_, v)| v.inserted_at)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_key);
                }
            }
        }
        guard.insert(
            key,
            CachedEntry {
                value,
                inserted_at: Instant::now(),
            },
        );
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
    }

    pub fn remove(&self, key: &K) {
        if let Ok(mut guard) = self.entries.write() {
            guard.remove(key);
        }
    }

    pub fn retain<F: FnMut(&K, &V) -> bool>(&self, mut f: F) {
        if let Ok(mut guard) = self.entries.write() {
            guard.retain(|k, entry| f(k, &entry.value));
        }
    }
}

pub struct AppState {
    pub db: Database,
    pub secrets: Arc<dyn SecretStore>,
    pub player: Arc<dyn PlayerBackend>,
    pub embedded: Arc<EmbeddedMpvManager>,
    pub simkl: Arc<SimklProvider>,
    pub proxy: Arc<StreamProxy>,
    pub providers: Arc<ProviderRegistry>,
    pub extensions: Arc<crate::extensions::SharedExtensionManager>,
    pub downloads: crate::downloads::DownloadManager,
    pub detail_cache: Arc<TtlCache<(String, String), MediaDetail>>,
    pub stream_cache: Arc<TtlCache<(String, String, String), ResolvedStreamsResult>>,
}

impl AppState {
    pub fn clear_media_caches(&self) {
        self.detail_cache.clear();
        self.stream_cache.clear();
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn record_stream_playback_failure(
        &self,
        plugin_id: &str,
        item_id: &str,
        stream_url: &str,
        headers: Option<&HashMap<String, String>>,
        source_label: Option<&str>,
    ) {
        if let Some((host, host_key)) =
            crate::stream_fallback::stream_host_probe_key(stream_url, headers)
        {
            if !crate::stream_fallback::is_shared_multi_file_host(&host) {
                self.extensions.mark_stream_host_blocked(&host_key);
            }
        }
        if let Some(prefix) = source_label
            .and_then(crate::stream_fallback::extract_plugin_prefix_from_source_label)
        {
            self.extensions.demote_nuvio_plugin_by_name(prefix);
        }
        self.detail_cache
            .remove(&(plugin_id.to_string(), item_id.to_string()));
        self.stream_cache
            .retain(|(p, i, _), _| !(p == plugin_id && i == item_id));
    }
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
pub async fn search_stremio_catalogs(
    state: State<'_, AppState>,
    query: String,
    category: String,
    limit: Option<usize>,
) -> Result<Vec<CatalogItem>, AppError> {
    let trimmed = query.trim();
    if trimmed.len() < 2 {
        return Ok(Vec::new());
    }
    let cap = limit.unwrap_or(36);
    let addons = state.db.list_enabled_stremio_manifests()?;
    let (mut found, tmdb_hits) = tokio::join!(
        async {
            if addons.is_empty() {
                Vec::new()
            } else {
                crate::stremio::search_stremio_addons(&addons, trimmed, &category, cap).await
            }
        },
        crate::enrichment::search_tmdb_catalog(&state.secrets, trimmed, &category, cap.min(18))
    );

    if !tmdb_hits.is_empty() {
        let primary_repo = addons
            .iter()
            .find(|(id, url, _)| {
                url.to_ascii_lowercase().contains("v3-cinemeta.strem.io")
                    || id.to_ascii_lowercase().contains("cinemeta")
            })
            .or_else(|| addons.first());
        if let Some((repo_id, source_url, _)) = primary_repo {
            let repo_name = if source_url.to_ascii_lowercase().contains("cinemeta") {
                "TMDB / Cinemeta".to_string()
            } else {
                "TMDB".to_string()
            };
            let mut seen_tmdb: std::collections::HashSet<u64> = found
                .iter()
                .filter_map(|(_, _, item)| item.external_ids.as_ref().and_then(|e| e.tmdb_id))
                .collect();
            let mut seen_title_year: std::collections::HashSet<(String, Option<i32>)> = found
                .iter()
                .map(|(_, _, item)| (item.title.trim().to_ascii_lowercase(), item.year))
                .collect();
            for item in tmdb_hits {
                let tid = item.external_ids.as_ref().and_then(|e| e.tmdb_id);
                let ty_key = (item.title.trim().to_ascii_lowercase(), item.year);
                if tid.is_some_and(|id| seen_tmdb.contains(&id))
                    || seen_title_year.contains(&ty_key)
                {
                    continue;
                }
                if let Some(id) = tid {
                    seen_tmdb.insert(id);
                }
                seen_title_year.insert(ty_key);
                found.push((repo_id.clone(), repo_name.clone(), item));
            }
        }
    }

    if found.is_empty() {
        return Ok(Vec::new());
    }
    state.db.upsert_search_catalog_items(&found)
}

#[tauri::command]
pub async fn get_media_detail(
    state: State<'_, AppState>,
    plugin_id: String,
    item_id: String,
) -> Result<MediaDetail, AppError> {
    let cache_key = (plugin_id.clone(), item_id.clone());
    if let Some(mut cached) = state.detail_cache.get(&cache_key) {
        if let Ok(fresh) = state.db.get_media_detail(&plugin_id, &item_id) {
            cached.item.is_favorite = fresh.item.is_favorite;
            cached.item.progress_secs = fresh.item.progress_secs;
            cached.item.duration_secs = fresh.item.duration_secs;
            cached.item.completed = fresh.item.completed;
            cached.simkl_status = fresh.simkl_status;
        }
        if let Ok(progress_map) = state.db.get_episode_progress_map(&plugin_id, &item_id) {
            for s in &mut cached.seasons {
                for ep in &mut s.episodes {
                    if let Some(&(pos, dur, comp)) = progress_map.get(&ep.episode_key) {
                        ep.position_secs = pos;
                        ep.duration_secs = dur;
                        ep.completed = comp;
                    }
                }
            }
        }
        return Ok(cached);
    }

    let mut detail = state.db.get_media_detail(&plugin_id, &item_id)?;
    let source_type = state.db.get_repo_source_type(&plugin_id)?;
    let stremio_addons = state.db.list_enabled_stremio_manifests()?;
    let has_stream_addon = any_addon_declares_stream_resource(&stremio_addons);
    let has_nuvio_ext = state.extensions.has_enabled_nuvio();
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

        let should_prefetch_streams = has_stream_addon
            && detail.seasons.is_empty()
            && detail.sources.is_empty()
            && !initial_type.eq_ignore_ascii_case("series");

        let fetch_result = tokio::time::timeout(Duration::from_secs(22), async {
            if should_prefetch_streams {
                let (meta_opt, stream_res) = tokio::join!(
                    resolve_stremio_meta(&stremio_addons, &plugin_id, &initial_type, &item_id),
                    resolve_stremio_streams_and_subs_with_timeout(
                        &stremio_addons,
                        &initial_type,
                        &item_id,
                        12
                    )
                );
                (meta_opt, Some(stream_res))
            } else {
                let meta_opt =
                    resolve_stremio_meta(&stremio_addons, &plugin_id, &initial_type, &item_id)
                        .await;
                (meta_opt, None)
            }
        })
        .await;

        let (meta_opt, prefetched_streams) = fetch_result.unwrap_or((None, None));
        let (mut initial_sources, mut skipped_p2p_count) =
            prefetched_streams.unwrap_or_default();

        if let Some(meta) = meta_opt {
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
            if let Some(is_anime) = meta.is_anime {
                let _ = state
                    .db
                    .update_media_anime_flag(&plugin_id, &item_id, is_anime);
            }
            if detail.item.external_ids.imdb_id.is_none() && meta.imdb_id.is_some() {
                detail.item.external_ids.imdb_id = meta.imdb_id;
            }
            if detail.item.external_ids.tmdb_id.is_none() && meta.tmdb_id.is_some() {
                detail.item.external_ids.tmdb_id = meta.tmdb_id;
            }
            if let Some(tmdb_id) = detail.item.external_ids.tmdb_id {
                if let Some(tt_id) = detail
                    .item
                    .external_ids
                    .imdb_id
                    .as_deref()
                    .filter(|s| s.starts_with("tt"))
                    .or_else(|| item_id.starts_with("tt").then_some(item_id.as_str()))
                {
                    crate::enrichment::cache_tmdb_id(&state.db, &effective_type, tt_id, tmdb_id);
                }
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

        let is_tmdb_item = item_id.len() > 5 && item_id[..5].eq_ignore_ascii_case("tmdb:");
        let needs_tmdb_enrichment = is_tmdb_item
            || detail.item.description.is_none()
            || detail.item.backdrop_url.is_none()
            || detail.item.poster_url.is_none()
            || detail.item.rating.is_none()
            || detail.item.external_ids.tmdb_id.is_none();
        if needs_tmdb_enrichment {
            if let Some(tmdb_detail) = crate::enrichment::fetch_tmdb_detail_for_item(
                &state.db,
                &state.secrets,
                detail.item.external_ids.tmdb_id,
                detail.item.external_ids.imdb_id.as_deref(),
                &detail.item.title,
                detail.item.year,
                detail.item.category,
            )
            .await
            {
                if detail.item.description.is_none() {
                    detail.item.description = tmdb_detail.enriched.description;
                }
                if detail.item.backdrop_url.is_none() {
                    detail.item.backdrop_url = tmdb_detail.enriched.backdrop_url;
                }
                if detail.item.poster_url.is_none() {
                    detail.item.poster_url = tmdb_detail.poster_url;
                }
                if detail.item.rating.is_none() {
                    detail.item.rating = tmdb_detail.enriched.rating;
                }
                if detail.item.year.is_none() {
                    detail.item.year = tmdb_detail.enriched.year;
                }
                if detail.item.genres.is_empty() && !tmdb_detail.enriched.genres.is_empty() {
                    detail.item.genres = tmdb_detail.enriched.genres;
                }
                if detail.item.external_ids.tmdb_id.is_none() {
                    detail.item.external_ids.tmdb_id = tmdb_detail.enriched.tmdb_id;
                }
                if detail.item.external_ids.imdb_id.is_none() {
                    detail.item.external_ids.imdb_id = tmdb_detail.enriched.imdb_id;
                }
                if detail.seasons.is_empty() && !tmdb_detail.seasons.is_empty() {
                    let progress_map = state.db.get_episode_progress_map(&plugin_id, &item_id)?;
                    let mut seasons = tmdb_detail.seasons;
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
                }
            }
        }

        if detail.seasons.is_empty() && detail.sources.is_empty() {
            if has_stream_addon && initial_sources.is_empty() {
                let target_id = single_video_id.as_deref().unwrap_or(&item_id);
                let primary_changed =
                    target_id != item_id || !effective_type.eq_ignore_ascii_case(&initial_type);
                if !should_prefetch_streams || primary_changed {
                    let (found, found_skipped) = resolve_stremio_streams_and_subs_with_timeout(
                        &stremio_addons,
                        &effective_type,
                        target_id,
                        10,
                    )
                    .await;
                    initial_sources = found;
                    skipped_p2p_count = found_skipped;
                }
                if initial_sources.is_empty() {
                    if let Some(tt_id) = detail
                        .item
                        .external_ids
                        .imdb_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| s.starts_with("tt") && *s != target_id && *s != item_id)
                    {
                        let (imdb_sources, imdb_skipped) =
                            resolve_stremio_streams_and_subs_with_timeout(
                                &stremio_addons,
                                &effective_type,
                                tt_id,
                                10,
                            )
                            .await;
                        if !imdb_sources.is_empty() {
                            initial_sources = imdb_sources;
                            skipped_p2p_count = imdb_skipped;
                        } else {
                            skipped_p2p_count += imdb_skipped;
                        }
                    }
                }
            }
            detail.sources = if initial_sources.is_empty() {
                initial_sources
            } else {
                let empty_excluded = std::collections::HashSet::new();
                crate::stream_fallback::verify_and_rank_sources(
                    initial_sources,
                    &state.extensions,
                    &empty_excluded,
                    detail.item.external_ids.tmdb_id,
                    detail.item.external_ids.imdb_id.as_deref(),
                    &detail.item.title,
                    detail.item.year,
                    detail.item.category == MediaCategory::Movies,
                )
                .await
            };
            detail.skipped_p2p_count = skipped_p2p_count;
        }
    }

    if has_nuvio_ext
        && detail.seasons.is_empty()
        && detail.item.stream_url.is_none()
        && detail.item.category != MediaCategory::Series
        && detail.item.category != MediaCategory::Live
    {
        let empty_excluded = std::collections::HashSet::new();
        let nuvio_sources = crate::stream_fallback::resolve_nuvio_streams(
            &state.db,
            &state.secrets,
            &state.extensions,
            detail.item.external_ids.tmdb_id,
            detail.item.external_ids.imdb_id.as_deref(),
            &item_id,
            &detail.item.title,
            detail.item.year,
            detail.item.category,
            None,
            18,
            &empty_excluded,
        )
        .await;
        if !nuvio_sources.is_empty() {
            crate::stream_fallback::append_dedup_sources(&mut detail.sources, nuvio_sources);
            detail.skipped_p2p_count = 0;
        }
    }

    if detail.seasons.is_empty()
        && detail.sources.is_empty()
        && detail.item.stream_url.is_none()
        && detail.item.category != MediaCategory::Series
        && detail.item.category != MediaCategory::Live
    {
        let fallback_sources = fallback_resolve_streams(
            &state.providers,
            &state.extensions,
            &plugin_id,
            &detail.item.title,
            detail.item.year,
            detail.item.category,
            None,
            15,
        )
        .await;
        let verified_fallback = if fallback_sources.is_empty() {
            fallback_sources
        } else {
            let empty_excluded = std::collections::HashSet::new();
            crate::stream_fallback::verify_and_rank_sources(
                fallback_sources,
                &state.extensions,
                &empty_excluded,
                detail.item.external_ids.tmdb_id,
                detail.item.external_ids.imdb_id.as_deref(),
                &detail.item.title,
                detail.item.year,
                detail.item.category == MediaCategory::Movies,
            )
            .await
        };
        merge_fallback_sources(&mut detail.sources, &mut detail.skipped_p2p_count, verified_fallback);
    }

    detail.no_stream_addons_installed = source_type.as_deref() == Some("stremio")
        && detail.sources.is_empty()
        && detail.skipped_p2p_count == 0
        && detail.item.stream_url.is_none()
        && !has_stream_addon
        && !has_nuvio_ext;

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

    if !detail.seasons.is_empty() || !detail.sources.is_empty() {
        state.detail_cache.insert(cache_key, detail.clone());
    }

    Ok(detail)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn resolve_media_streams(
    state: State<'_, AppState>,
    plugin_id: String,
    item_id: String,
    category: MediaCategory,
    stremio_video_id: Option<String>,
    stremio_type: Option<String>,
    force_refresh: Option<bool>,
    exclude_hosts: Option<Vec<String>>,
    failed_source_labels: Option<Vec<String>>,
) -> Result<ResolvedStreamsResult, AppError> {
    let force = force_refresh.unwrap_or(false);
    let excluded_host_set: std::collections::HashSet<String> = exclude_hosts
        .unwrap_or_default()
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();

    if force {
        state.extensions.clear_nuvio_stream_cache();
        state
            .detail_cache
            .remove(&(plugin_id.clone(), item_id.clone()));
        state
            .stream_cache
            .retain(|(p, i, _), _| !(p == &plugin_id && i == &item_id));
        for host in &excluded_host_set {
            state
                .extensions
                .mark_stream_host_blocked(&format!("{host}|"));
        }
        for label in failed_source_labels.unwrap_or_default() {
            if let Some(prefix) =
                crate::stream_fallback::extract_plugin_prefix_from_source_label(&label)
            {
                state.extensions.demote_nuvio_plugin_by_name(prefix);
            }
        }
    }

    let detail = state.db.get_media_detail(&plugin_id, &item_id)?;
    if !force
        && stremio_video_id.is_none()
        && category != MediaCategory::Series
        && !detail.sources.is_empty()
    {
        return Ok(ResolvedStreamsResult {
            sources: detail.sources,
            skipped_p2p_count: 0,
            no_stream_addons_installed: false,
        });
    }

    let addons = state.db.list_enabled_stremio_manifests()?;
    let has_stream_addon = any_addon_declares_stream_resource(&addons);
    let has_nuvio_ext = state.extensions.has_enabled_nuvio();

    let target_id = stremio_video_id.as_deref().unwrap_or(&item_id);
    let stream_cache_key = (plugin_id.clone(), item_id.clone(), target_id.to_string());
    if !force {
        if let Some(cached_streams) = state.stream_cache.get(&stream_cache_key) {
            if !cached_streams.sources.is_empty() {
                return Ok(cached_streams);
            }
        }
    }

    let stremio_fut = async {
        if !addons.is_empty() && has_stream_addon {
            let primary_type = stremio_type
                .as_deref()
                .or(detail.item.stremio_type.as_deref())
                .unwrap_or_else(|| map_category_to_stremio_type(category));

            let (mut stremio_sources, mut stremio_skipped) =
                resolve_stremio_streams_with_fallback(&addons, primary_type, target_id).await;

            if stremio_video_id.is_none() && stremio_sources.is_empty() {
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
                    if !imdb_sources.is_empty() {
                        stremio_sources = imdb_sources;
                        stremio_skipped = imdb_skipped;
                    } else {
                        stremio_skipped += imdb_skipped;
                    }
                }
            }
            (stremio_sources, stremio_skipped)
        } else {
            (Vec::new(), 0)
        }
    };

    let nuvio_fut = async {
        if has_nuvio_ext {
            crate::stream_fallback::resolve_nuvio_streams(
                &state.db,
                &state.secrets,
                &state.extensions,
                detail.item.external_ids.tmdb_id,
                detail.item.external_ids.imdb_id.as_deref(),
                &item_id,
                &detail.item.title,
                detail.item.year,
                category,
                stremio_video_id.as_deref(),
                if force { 26 } else { 20 },
                &excluded_host_set,
            )
            .await
        } else {
            Vec::new()
        }
    };

    let ((stremio_raw_sources, mut skipped_p2p_count), nuvio_sources) =
        tokio::join!(stremio_fut, nuvio_fut);
    let mut sources = if stremio_raw_sources.is_empty() {
        stremio_raw_sources
    } else {
        crate::stream_fallback::verify_and_rank_sources(
            stremio_raw_sources,
            &state.extensions,
            &excluded_host_set,
            detail.item.external_ids.tmdb_id,
            detail.item.external_ids.imdb_id.as_deref(),
            &detail.item.title,
            detail.item.year,
            category == MediaCategory::Movies,
        )
        .await
    };
    if !nuvio_sources.is_empty() {
        crate::stream_fallback::append_dedup_sources(&mut sources, nuvio_sources);
        skipped_p2p_count = 0;
    }

    if sources.is_empty() {
        let fallback_sources = fallback_resolve_streams(
            &state.providers,
            &state.extensions,
            &plugin_id,
            &detail.item.title,
            detail.item.year,
            category,
            stremio_video_id.as_deref(),
            12,
        )
        .await;
        let verified_fallback = if fallback_sources.is_empty() {
            fallback_sources
        } else {
            crate::stream_fallback::verify_and_rank_sources(
                fallback_sources,
                &state.extensions,
                &excluded_host_set,
                detail.item.external_ids.tmdb_id,
                detail.item.external_ids.imdb_id.as_deref(),
                &detail.item.title,
                detail.item.year,
                category == MediaCategory::Movies,
            )
            .await
        };
        merge_fallback_sources(&mut sources, &mut skipped_p2p_count, verified_fallback);
    }

    if !excluded_host_set.is_empty() {
        sources.retain(|src| {
            reqwest::Url::parse(&src.url)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                .is_none_or(|h| !excluded_host_set.contains(&h))
        });
    }

    let no_stream_addons_installed =
        sources.is_empty() && skipped_p2p_count == 0 && !has_stream_addon && !has_nuvio_ext;

    let result = ResolvedStreamsResult {
        sources,
        skipped_p2p_count,
        no_stream_addons_installed,
    };
    if !result.sources.is_empty() {
        state.stream_cache.insert(stream_cache_key, result.clone());
    }
    Ok(result)
}

pub(crate) fn build_cross_source_video_id(
    imdb_id: Option<&str>,
    season: Option<u32>,
    episode: Option<u32>,
) -> Option<String> {
    let clean_imdb = imdb_id
        .map(str::trim)
        .filter(|s| s.starts_with("tt"));
    match (season, episode) {
        (Some(se), Some(ep)) => Some(format!("{}:{se}:{ep}", clean_imdb.unwrap_or("title"))),
        (None, Some(ep)) => Some(format!("title:1:{ep}")),
        (_, None) => None,
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn resolve_cross_source_streams(
    state: State<'_, AppState>,
    exclude_plugin_id: String,
    title: String,
    year: Option<i32>,
    category: MediaCategory,
    imdb_id: Option<String>,
    season: Option<u32>,
    episode: Option<u32>,
) -> Result<Vec<StreamSource>, AppError> {
    let trimmed_title = title.trim();
    if trimmed_title.is_empty() || category == MediaCategory::Live {
        return Ok(Vec::new());
    }
    let clean_imdb = imdb_id
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("tt"));
    let stremio_video_id = build_cross_source_video_id(clean_imdb, season, episode);

    let addons = state
        .db
        .list_enabled_stremio_manifests()
        .unwrap_or_default();
    let has_stream_addon = any_addon_declares_stream_resource(&addons);
    let has_nuvio_ext = state.extensions.has_enabled_nuvio();
    let excluded_hosts = std::collections::HashSet::new();

    let stremio_fut = async {
        if !addons.is_empty() && has_stream_addon {
            if let Some(tt) = clean_imdb {
                let primary_type = map_category_to_stremio_type(category);
                let target_id = stremio_video_id.as_deref().unwrap_or(tt);
                return resolve_stremio_streams_with_fallback(&addons, primary_type, target_id)
                    .await
                    .0;
            }
        }
        Vec::new()
    };

    let nuvio_fut = async {
        if has_nuvio_ext {
            crate::stream_fallback::resolve_nuvio_streams(
                &state.db,
                &state.secrets,
                &state.extensions,
                None,
                clean_imdb,
                clean_imdb.unwrap_or(""),
                trimmed_title,
                year,
                category,
                stremio_video_id.as_deref(),
                20,
                &excluded_hosts,
            )
            .await
        } else {
            Vec::new()
        }
    };

    let fallback_fut = fallback_resolve_streams(
        &state.providers,
        &state.extensions,
        &exclude_plugin_id,
        trimmed_title,
        year,
        category,
        stremio_video_id.as_deref(),
        15,
    );

    let (stremio_raw, nuvio_sources, fallback_raw) =
        tokio::join!(stremio_fut, nuvio_fut, fallback_fut);

    let mut combined_raw = stremio_raw;
    crate::stream_fallback::append_dedup_sources(&mut combined_raw, fallback_raw);

    let mut sources = if combined_raw.is_empty() {
        combined_raw
    } else {
        crate::stream_fallback::verify_and_rank_sources(
            combined_raw,
            &state.extensions,
            &excluded_hosts,
            None,
            clean_imdb,
            trimmed_title,
            year,
            category == MediaCategory::Movies,
        )
        .await
    };

    if !nuvio_sources.is_empty() {
        crate::stream_fallback::append_dedup_sources(&mut sources, nuvio_sources);
    }

    Ok(sources)
}

pub(crate) fn merge_fallback_sources(
    sources: &mut Vec<StreamSource>,
    skipped_p2p_count: &mut usize,
    fallback_sources: Vec<StreamSource>,
) {
    if !fallback_sources.is_empty() {
        *sources = fallback_sources;
        *skipped_p2p_count = 0;
    }
}

pub(crate) fn should_prune_stremio_items(
    total_targets: usize,
    succeeded_targets: usize,
    item_count: usize,
) -> bool {
    if total_targets == 0 {
        return true;
    }
    succeeded_targets == total_targets && item_count > 0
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
        if is_stremio_unconfigured(&val) {
            return Err(AppError::RepoValidationFailed {
                message: "This Stremio addon requires configuration first (behaviorHints.configurationRequired is true). Open its configure page, save your settings, and paste the generated manifest.json URL.".to_string(),
            });
        }
        let Some(url) = source_url else {
            return Err(AppError::RepoValidationFailed {
                message: "Stremio addons must be added using their Remote URL (manifest.json or stremio://) so WinStream can fetch catalogs and streams.".to_string(),
            });
        };
        if track_completeness {
            let outcome = fetch_stremio_addon_with_stats(url, raw_text).await?;
            let prune_missing = should_prune_stremio_items(
                outcome.total_targets,
                outcome.succeeded_targets,
                outcome.repo.items.len(),
            );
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
    let res = state
        .db
        .add_parsed_repository(&repo, &source_type, Some(normalized_url), &stored_raw)?;
    state.clear_media_caches();
    Ok(res)
}

#[tauri::command]
pub async fn add_repo_from_json(
    state: State<'_, AppState>,
    raw_json: String,
) -> Result<RepositorySummary, AppError> {
    let (repo, source_type, stored_raw, _) =
        parse_ingested_source(&raw_json, None, false).await?;
    let res = state
        .db
        .add_parsed_repository(&repo, &source_type, None, &stored_raw)?;
    state.clear_media_caches();
    Ok(res)
}

#[tauri::command]
pub fn toggle_repo(
    state: State<'_, AppState>,
    repo_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    state.db.toggle_repo(&repo_id, enabled)?;
    state.clear_media_caches();
    Ok(())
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
    let res = state.db.refresh_parsed_repository_with_options(
        &repo_id,
        &repo,
        &source_type,
        Some(normalized_url),
        &stored_raw,
        prune_missing,
    )?;
    state.clear_media_caches();
    Ok(res)
}

pub const DEFAULT_CATALOG_MANIFEST_URL: &str = "https://v3-cinemeta.strem.io/manifest.json";
pub const DEFAULT_CATALOG_SEEDED_KEY: &str = "default_catalog_seeded";
pub const DEFAULT_CATALOG_REPO_ID: &str = "stremio-com-linvo-cinemeta";

pub fn should_seed_default_catalog(
    already_seeded: bool,
    catalog_item_count: usize,
    existing_repos: &[RepositorySummary],
) -> bool {
    if already_seeded || catalog_item_count > 0 {
        return false;
    }
    !existing_repos.iter().any(|r| {
        r.id == DEFAULT_CATALOG_REPO_ID
            || r.source_url
                .as_deref()
                .is_some_and(|u| u.to_ascii_lowercase().contains("v3-cinemeta.strem.io"))
    })
}

async fn install_or_refresh_default_catalog(
    db: &Database,
    detail_cache: &TtlCache<(String, String), MediaDetail>,
    stream_cache: &TtlCache<(String, String, String), ResolvedStreamsResult>,
) -> Result<RepositorySummary, AppError> {
    let normalized_url = normalize_stremio_url(DEFAULT_CATALOG_MANIFEST_URL);
    let raw_text = fetch_remote_repo_json(&normalized_url).await?;
    let (repo, source_type, stored_raw, prune_missing) =
        parse_ingested_source(&raw_text, Some(&normalized_url), true).await?;

    let existing = db.list_repositories()?;
    let matched_id = existing
        .iter()
        .find(|r| {
            r.id == repo.id
                || r.source_url
                    .as_deref()
                    .is_some_and(|u| u.to_ascii_lowercase().contains("v3-cinemeta.strem.io"))
        })
        .map(|r| r.id.clone());

    let summary = if let Some(existing_id) = matched_id {
        let _ = db.toggle_repo(&existing_id, true);
        db.refresh_parsed_repository_with_options(
            &existing_id,
            &repo,
            &source_type,
            Some(normalized_url),
            &stored_raw,
            prune_missing,
        )?
    } else {
        db.add_parsed_repository(&repo, &source_type, Some(normalized_url), &stored_raw)?
    };

    let _ = db.set_setting_raw(DEFAULT_CATALOG_SEEDED_KEY, "true");
    detail_cache.clear();
    stream_cache.clear();
    Ok(summary)
}

pub async fn seed_default_catalog_if_needed(
    db: Database,
    detail_cache: Arc<TtlCache<(String, String), MediaDetail>>,
    stream_cache: Arc<TtlCache<(String, String, String), ResolvedStreamsResult>>,
    app_handle: AppHandle,
) {
    let already_seeded = db
        .get_setting_raw(DEFAULT_CATALOG_SEEDED_KEY)
        .ok()
        .flatten()
        .is_some_and(|v| v == "true");
    let catalog_count = db
        .query_catalog("", "all", 1, 0)
        .map(|p| p.total)
        .unwrap_or(0);
    let repos = db.list_repositories().unwrap_or_default();

    if !should_seed_default_catalog(already_seeded, catalog_count, &repos) {
        if !already_seeded && catalog_count > 0 {
            let _ = db.set_setting_raw(DEFAULT_CATALOG_SEEDED_KEY, "true");
        }
        return;
    }

    match install_or_refresh_default_catalog(&db, &detail_cache, &stream_cache).await {
        Ok(summary) => {
            crate::diagnostics::log_info(
                "startup",
                format!(
                    "Seeded default catalog '{}' ({} items)",
                    summary.name, summary.item_count
                ),
            );
            let _ = app_handle.emit("winstream:catalog-seeded", ());
        }
        Err(err) => {
            crate::diagnostics::log_warn(
                "startup",
                format!("Default catalog seed skipped (offline/fetch error): {err}"),
            );
        }
    }
}

#[tauri::command]
pub async fn load_default_catalog(
    state: State<'_, AppState>,
) -> Result<RepositorySummary, AppError> {
    install_or_refresh_default_catalog(&state.db, &state.detail_cache, &state.stream_cache).await
}

#[tauri::command]
pub fn remove_repo(state: State<'_, AppState>, repo_id: String) -> Result<(), AppError> {
    state.db.remove_repo(&repo_id)?;
    if repo_id == DEFAULT_CATALOG_REPO_ID {
        let _ = state.db.set_setting_raw(DEFAULT_CATALOG_SEEDED_KEY, "true");
    }
    state.clear_media_caches();
    Ok(())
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
pub fn list_history(state: State<'_, AppState>) -> Result<Vec<WatchHistoryEntry>, AppError> {
    state.db.list_history(200)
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
    let dns_changed = patch.dns_mode.is_some();
    let updated = state.db.update_settings(patch)?;
    if dns_changed {
        crate::providers::native::set_global_dns_mode(updated.dns_mode);
        state.clear_media_caches();
        state.extensions.clear_nuvio_stream_cache();
        state.extensions.clear_dead_stream_hosts();
    }
    Ok(updated)
}

#[tauri::command]
pub async fn test_dns_mode(dns_mode: crate::models::DnsMode) -> Result<String, AppError> {
    let label = match dns_mode {
        crate::models::DnsMode::System => "System DNS",
        crate::models::DnsMode::Cloudflare => "Cloudflare DoH (1.1.1.1)",
        crate::models::DnsMode::Google => "Google DoH (8.8.8.8)",
    };
    let (ips, ms) = crate::providers::native::test_doh_resolver(dns_mode)
        .await
        .map_err(|message| AppError::StorageError { message })?;
    let first_ip = ips
        .first()
        .map(ToString::to_string)
        .unwrap_or_else(|| "ok".to_string());
    Ok(format!("{label} OK — example.com -> {first_ip} ({ms} ms)"))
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
    let bdix_allowlist = state.providers.enabled_bdix_allowlist();
    state
        .proxy
        .register_stream_with_bdix_allowlist(
            &url,
            headers.as_ref(),
            convert_srt.unwrap_or(false),
            &bdix_allowlist,
        )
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
    let _ = state.db.set_history_episode_numbers(
        &request.plugin_id,
        &request.item_id,
        request.episode_key.as_deref(),
        request.season_number,
        request.episode_number,
    );

    let tracker: Arc<dyn TrackerProvider> = state.simkl.clone();
    let db_enrich = state.db.clone();
    let title = request.title;
    let category = request.category;
    let season_number = request.season_number;
    let episode_number = request.episode_number;
    let external_ids = request.external_ids;
    tauri::async_runtime::spawn(async move {
        let resolved_ids = ensure_external_ids(&db_enrich, &title, category, external_ids).await;
        let _ = tracker
            .scrobble(ScrobbleEvent {
                action: ScrobbleAction::Start,
                title,
                category,
                season_number,
                episode_number,
                progress_pct: 0.0,
                external_ids: resolved_ids,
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
    let was_completed = state
        .db
        .is_history_completed(
            &report.plugin_id,
            &report.item_id,
            report.episode_key.as_deref(),
        )
        .unwrap_or(false);
    let completed =
        was_completed || report.ended || (report.duration_secs > 0.0 && pct >= threshold);
    let newly_completed = !was_completed && completed;

    state.db.update_watch_progress(
        &report.plugin_id,
        &report.item_id,
        report.episode_key.as_deref(),
        report.position_secs,
        report.duration_secs,
        completed,
    )?;
    let _ = state.db.set_history_episode_numbers(
        &report.plugin_id,
        &report.item_id,
        report.episode_key.as_deref(),
        report.season_number,
        report.episode_number,
    );

    let action = if report.ended || newly_completed {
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
        let db_enrich = state.db.clone();
        tauri::async_runtime::spawn(async move {
            let resolved_ids =
                ensure_external_ids(&db_enrich, &report.title, report.category, report.external_ids)
                    .await;
            let _ = tracker
                .scrobble(ScrobbleEvent {
                    action: scrobble_action,
                    title: report.title,
                    category: report.category,
                    season_number: report.season_number,
                    episode_number: report.episode_number,
                    progress_pct: if completed { pct.max(100.0) } else { pct },
                    external_ids: resolved_ids,
                    completed,
                })
                .await;
        });
    }

    Ok(completed)
}

async fn maybe_proxy_for_doh_mpv(state: &AppState, request: &PlayRequest) -> Option<String> {
    if crate::providers::native::get_global_dns_mode() == crate::models::DnsMode::System {
        return None;
    }
    let parsed = url::Url::parse(request.stream_url.trim()).ok()?;
    let host = parsed
        .host_str()?
        .trim_matches(['[', ']'])
        .trim_end_matches('.');
    if host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return None;
    }
    let bdix_allowlist = state.providers.enabled_bdix_allowlist();
    if crate::proxy::match_bdix_allowlist(&request.stream_url, &bdix_allowlist).is_some() {
        return None;
    }
    // Route all non-BDIX domain streams through the local DoH-backed StreamProxy so
    // ISP public-IP DNS sinkholes (e.g. 218.248.112.60) and blocked HLS segments are bypassed.
    state
        .proxy
        .register_stream_with_bdix_allowlist(
            &request.stream_url,
            request.headers.as_ref(),
            false,
            &bdix_allowlist,
        )
        .await
        .ok()
}

#[tauri::command]
pub async fn embedded_mpv_start(
    app: AppHandle,
    state: State<'_, AppState>,
    payload: EmbeddedMpvStartPayload,
) -> Result<EmbeddedMpvSnapshot, AppError> {
    let mpv_url_override = maybe_proxy_for_doh_mpv(&state, &payload.request).await;
    let tracker: Arc<dyn TrackerProvider> = state.simkl.clone();
    state
        .embedded
        .start(app, payload, state.db.clone(), tracker, mpv_url_override)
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
pub fn embedded_mpv_sync_bounds(app: AppHandle, state: State<'_, AppState>) {
    state.embedded.sync_bounds(&app);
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
    static LANG_SCAN_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    let http = LANG_SCAN_HTTP_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(6))
                .redirect(crate::providers::native::public_redirect_policy(5))
                .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
                .user_agent(concat!("WinStream/", env!("CARGO_PKG_VERSION")))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
        .clone();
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
        if scanned.is_multiple_of(3) || scanned == total {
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

#[tauri::command]
pub fn list_providers(state: State<'_, AppState>) -> Vec<ProviderInfo> {
    state.providers.list()
}

#[tauri::command]
pub fn list_json_providers(state: State<'_, AppState>) -> Result<Vec<JsonProviderStatus>, String> {
    state.providers.list_json_status()
}

#[tauri::command]
pub fn toggle_json_provider(
    state: State<'_, AppState>,
    provider_id: String,
    enabled: bool,
) -> Result<Vec<JsonProviderStatus>, String> {
    state.stream_cache.clear();
    state.providers.set_json_provider_enabled(&provider_id, enabled)
}

#[tauri::command]
pub fn list_native_providers(state: State<'_, AppState>) -> Vec<NativeProviderStatus> {
    state.providers.list_native_status()
}

#[tauri::command]
pub fn toggle_native_provider(
    state: State<'_, AppState>,
    provider_id: String,
    enabled: bool,
) -> Result<Vec<NativeProviderStatus>, String> {
    state.stream_cache.clear();
    state.providers.set_native_enabled(&provider_id, enabled)
}

#[tauri::command]
pub fn save_native_provider_endpoint(
    state: State<'_, AppState>,
    provider_id: String,
    url: String,
) -> Result<Vec<NativeProviderStatus>, String> {
    state.stream_cache.clear();
    state
        .providers
        .save_native_provider_endpoint(&provider_id, &url)
}

#[tauri::command]
pub fn clear_native_provider_endpoint(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<Vec<NativeProviderStatus>, String> {
    state.stream_cache.clear();
    state
        .providers
        .clear_native_provider_endpoint(&provider_id)
}

#[tauri::command]
pub fn get_moviebox_config(state: State<'_, AppState>) -> MovieBoxConfigStatus {
    state.providers.get_moviebox_config()
}

#[tauri::command]
pub fn save_moviebox_config(
    state: State<'_, AppState>,
    config: crate::providers::MovieBoxConfigInput,
) -> Result<Vec<NativeProviderStatus>, String> {
    state.stream_cache.clear();
    state.providers.save_moviebox_config(config)
}

#[tauri::command]
pub fn clear_moviebox_config(
    state: State<'_, AppState>,
) -> Result<Vec<NativeProviderStatus>, String> {
    state.stream_cache.clear();
    state.providers.clear_moviebox_config()
}

#[tauri::command]
pub fn get_providers_config_path(state: State<'_, AppState>) -> String {
    state.providers.config_path_string()
}

#[tauri::command]
pub fn get_providers_config_json(state: State<'_, AppState>) -> Result<String, String> {
    state.providers.read_config_json()
}

#[tauri::command]
pub fn save_providers_config(
    state: State<'_, AppState>,
    raw_json: String,
) -> Result<Vec<ProviderInfo>, String> {
    state.providers.save_config_json(&raw_json)
}

#[tauri::command]
pub fn reload_providers(state: State<'_, AppState>) -> Result<Vec<ProviderInfo>, String> {
    state.providers.reload()
}

#[tauri::command]
pub async fn search_media(
    state: State<'_, AppState>,
    provider_id: String,
    query: String,
) -> Result<Vec<ProviderMediaItem>, String> {
    let provider = state.providers.get(&provider_id)?;
    provider.search(&query).await
}

#[tauri::command]
pub async fn get_media_details(
    state: State<'_, AppState>,
    provider_id: String,
    media_id: String,
) -> Result<ProviderMediaDetails, String> {
    let provider = state.providers.get(&provider_id)?;
    provider.get_details(&media_id).await
}

#[tauri::command]
pub async fn get_streams(
    state: State<'_, AppState>,
    provider_id: String,
    media_id: String,
    episode_id: Option<String>,
) -> Result<Vec<ProviderStreamSource>, String> {
    let provider = state.providers.get(&provider_id)?;
    provider.get_streams(&media_id, episode_id.as_deref()).await
}

#[tauri::command]
pub async fn get_provider_feed(
    state: State<'_, AppState>,
    provider_id: String,
    feed: String,
) -> Result<Vec<ProviderMediaItem>, String> {
    let provider = state.providers.get(&provider_id)?;
    provider.get_feed(&feed).await
}

#[tauri::command]
pub fn play_stream(
    state: State<'_, AppState>,
    source: ProviderStreamSource,
) -> Result<PlayStreamResult, String> {
    let custom_path = state
        .db
        .get_settings()
        .ok()
        .map(|s| s.custom_mpv_path)
        .filter(|s| !s.trim().is_empty());
    dispatch_play_stream(source, custom_path.as_deref())
}

#[tauri::command]
pub fn save_temp_subtitle_file(
    app: AppHandle,
    filename: String,
    content: String,
) -> Result<String, String> {
    use tauri::Manager;
    if content.len() > 5 * 1024 * 1024 {
        return Err("Subtitle file exceeds 5 MB limit".to_string());
    }
    let ext = std::path::Path::new(&filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| matches!(e.as_str(), "srt" | "vtt" | "ass" | "ssa" | "sub"))
        .ok_or_else(|| "Only .srt, .vtt, .ass, .ssa, or .sub files are supported".to_string())?;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app_data_dir: {e}"))?
        .join("temp_subs");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create subtitle temp dir: {e}"))?;
    let out_path = dir.join(format!("{}.{ext}", uuid::Uuid::new_v4().simple()));
    std::fs::write(&out_path, content.as_bytes())
        .map_err(|e| format!("Failed to write subtitle file: {e}"))?;
    Ok(out_path.to_string_lossy().to_string())
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBackupSummary {
    pub repositories_restored: usize,
    pub repositories_skipped: usize,
    pub history_restored: usize,
    pub playlists_restored: usize,
    pub settings_restored: bool,
    pub providers_restored: usize,
    pub extension_repos_restored: usize,
}

#[tauri::command]
pub fn import_full_backup(
    state: State<'_, AppState>,
    raw_json: String,
) -> Result<ImportBackupSummary, AppError> {
    if raw_json.len() > 20 * 1024 * 1024 {
        return Err(AppError::RepoValidationFailed {
            message: "Backup file exceeds 20 MB limit".to_string(),
        });
    }
    let root: serde_json::Value = serde_json::from_str(&raw_json).map_err(|e| {
        AppError::RepoValidationFailed {
            message: format!("Invalid backup JSON: {e}"),
        }
    })?;

    let mut repositories_restored = 0usize;
    let mut repositories_skipped = 0usize;

    let repo_entries: Option<&Vec<serde_json::Value>> = root
        .get("repositories")
        .and_then(|v| {
            if let Some(arr) = v.as_array() {
                Some(arr)
            } else {
                v.get("repositories").and_then(|inner| inner.as_array())
            }
        });

    if let Some(entries) = repo_entries {
        for entry in entries {
            let source_type = entry
                .get("sourceType")
                .and_then(|v| v.as_str())
                .unwrap_or("json");
            let source_url = entry
                .get("sourceUrl")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let enabled = entry
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let Some(manifest_val) = entry.get("manifest") else {
                repositories_skipped += 1;
                continue;
            };
            let manifest_str = match serde_json::to_string(manifest_val) {
                Ok(s) => s,
                Err(_) => {
                    repositories_skipped += 1;
                    continue;
                }
            };
            let parsed_repo: Result<PluginRepository, _> = serde_json::from_str(&manifest_str);
            match parsed_repo {
                Ok(repo) => {
                    if state
                        .db
                        .add_parsed_repository(&repo, source_type, source_url, &manifest_str)
                        .is_ok()
                    {
                        if !enabled {
                            let _ = state.db.toggle_repo(&repo.id, false);
                        }
                        repositories_restored += 1;
                    } else {
                        repositories_skipped += 1;
                    }
                }
                Err(_) => {
                    repositories_skipped += 1;
                }
            }
        }
    }

    let mut history_restored = 0usize;
    if let Some(hist_val) = root.get("history") {
        if let Ok(entries) = serde_json::from_value::<Vec<WatchHistoryEntry>>(hist_val.clone()) {
            let sync_items: Vec<crate::models::SyncProgressItem> = entries
                .into_iter()
                .map(|h| {
                    let ts_ms = chrono::DateTime::parse_from_rfc3339(&h.played_at)
                        .map(|dt| dt.timestamp_millis())
                        .unwrap_or_else(|_| chrono::Utc::now().timestamp_millis());
                    crate::models::SyncProgressItem {
                        id: h.id,
                        profile_id: String::new(),
                        plugin_id: h.plugin_id,
                        item_id: h.item_id,
                        episode_key: h.episode_key.unwrap_or_default(),
                        title: h.title,
                        episode_title: h.episode_title,
                        season_number: h.season_number,
                        episode_number: h.episode_number,
                        stream_type: h.stream_type.as_str().to_string(),
                        quality: h.quality.as_str().to_string(),
                        category: h.category.as_str().to_string(),
                        poster_url: h.poster_url,
                        position_secs: h.position_secs,
                        duration_secs: h.duration_secs,
                        completed: h.completed,
                        updated_at: ts_ms,
                        deleted_at: None,
                    }
                })
                .collect();
            history_restored = state.db.merge_remote_watch_progress(&sync_items)?;
        }
    }

    let mut playlists_restored = 0usize;
    if let Some(pl_val) = root.get("syncedPlaylists") {
        if let Ok(items) =
            serde_json::from_value::<Vec<crate::sync::SyncPlaylistItem>>(pl_val.clone())
        {
            playlists_restored = items.len();
            if !items.is_empty() {
                state.db.upsert_synced_playlists(&items)?;
            }
        }
    }

    let mut settings_restored = false;
    if let Some(settings_val) = root.get("settings") {
        if let Ok(mut patch) = serde_json::from_value::<AppSettingsPatch>(settings_val.clone()) {
            // Preserve device-local mpv path and avoid overwriting existing Simkl Client ID with empty value
            patch.custom_mpv_path = None;
            if patch
                .simkl_client_id
                .as_deref()
                .is_some_and(|s| s.trim().is_empty())
            {
                patch.simkl_client_id = None;
            }
            state.db.update_settings(patch)?;
            settings_restored = true;
        }
    }

    let mut providers_restored = 0usize;
    if let Some(ps_val) = root.get("providerState") {
        if let Ok(ps) =
            serde_json::from_value::<crate::providers::ProviderBackupState>(ps_val.clone())
        {
            if let Ok(n) = state.providers.import_backup_state(&ps) {
                providers_restored = n;
            }
        }
    }

    let mut extension_repos_restored = 0usize;
    if let Some(ext_val) = root.get("extensionRepoUrls") {
        if let Ok(urls) = serde_json::from_value::<Vec<String>>(ext_val.clone()) {
            if let Ok(n) = state.extensions.import_repo_urls(&urls) {
                extension_repos_restored = n;
            }
        }
    }

    Ok(ImportBackupSummary {
        repositories_restored,
        repositories_skipped,
        history_restored,
        playlists_restored,
        settings_restored,
        providers_restored,
        extension_repos_restored,
    })
}

#[tauri::command]
pub fn clear_metadata_cache(state: State<'_, AppState>) -> Result<ClearCacheSummary, AppError> {
    state.clear_media_caches();
    state.extensions.clear_all_runtime_caches();
    let removed_db_rows = state.db.clear_transient_caches()?;
    Ok(ClearCacheSummary { removed_db_rows })
}

#[tauri::command]
pub fn export_full_backup(state: State<'_, AppState>) -> Result<String, AppError> {
    let repos = state.db.export_repos_backup()?;
    let repos_val: serde_json::Value = serde_json::from_str(&repos).unwrap_or(serde_json::json!([]));
    let history = state.db.list_history(500)?;
    let playlists = state.db.list_synced_playlists()?;
    let settings = state.db.get_settings()?;
    let provider_state = state.providers.export_backup_state();
    let extension_repo_urls = state.extensions.export_repo_urls();
    let payload = serde_json::json!({
        "backupVersion": 2,
        "exportedAt": chrono::Utc::now().to_rfc3339(),
        "repositories": repos_val,
        "history": history,
        "syncedPlaylists": playlists,
        "settings": settings,
        "providerState": provider_state,
        "extensionRepoUrls": extension_repo_urls,
    });
    serde_json::to_string_pretty(&payload).map_err(AppError::from)
}

pub(crate) async fn ensure_external_ids(
    db: &Database,
    title: &str,
    category: MediaCategory,
    existing: Option<ExternalIds>,
) -> Option<ExternalIds> {
    if let Some(ref ids) = existing {
        if crate::tracker::simkl::has_any_id(ids) {
            return existing;
        }
    }
    let mt = match category {
        MediaCategory::Series | MediaCategory::Anime => "series",
        _ => "movie",
    };
    let meta = crate::enrichment::resolve_metadata_for_title(db, title, None, mt).await?;
    let imdb_id = meta.imdb_id?;
    Some(ExternalIds {
        imdb_id: Some(imdb_id),
        ..existing.unwrap_or_default()
    })
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkWatchedPayload {
    pub plugin_id: String,
    pub item_id: String,
    pub episode_key: Option<String>,
    pub title: String,
    pub episode_title: Option<String>,
    pub category: MediaCategory,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub poster_url: Option<String>,
    pub external_ids: Option<ExternalIds>,
}

#[tauri::command]
pub async fn mark_episode_watched(
    state: State<'_, AppState>,
    payload: MarkWatchedPayload,
) -> Result<bool, AppError> {
    let _ = state.db.record_history_launch(
        &payload.plugin_id,
        &payload.item_id,
        payload.episode_key.as_deref(),
        &payload.title,
        payload.episode_title.as_deref(),
        "",
        crate::models::StreamType::Mp4,
        &crate::models::QualityBadge::Hls,
        payload.category,
        payload.poster_url.as_deref(),
        0.0,
    )?;
    state.db.update_watch_progress(
        &payload.plugin_id,
        &payload.item_id,
        payload.episode_key.as_deref(),
        0.0,
        0.0,
        true,
    )?;
    let _ = state.db.set_history_episode_numbers(
        &payload.plugin_id,
        &payload.item_id,
        payload.episode_key.as_deref(),
        payload.season_number,
        payload.episode_number,
    );

    let resolved_ids = ensure_external_ids(
        &state.db,
        &payload.title,
        payload.category,
        payload.external_ids,
    )
    .await;
    if resolved_ids.is_none() {
        return Ok(false);
    }

    let status = state.simkl.account_status().await?;
    if !status.connected {
        return Ok(false);
    }

    state
        .simkl
        .scrobble(ScrobbleEvent {
            action: ScrobbleAction::Stop,
            title: payload.title,
            category: payload.category,
            season_number: payload.season_number,
            episode_number: payload.episode_number,
            progress_pct: 100.0,
            external_ids: resolved_ids,
            completed: true,
        })
        .await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ttl_cache_handles_hit_expiry_eviction_and_clear() {
        let cache = TtlCache::new(Duration::from_millis(60), 2);
        cache.insert("a".to_string(), 1);
        cache.insert("b".to_string(), 2);
        assert_eq!(cache.get(&"a".to_string()), Some(1));
        assert_eq!(cache.get(&"b".to_string()), Some(2));

        // Evicts oldest when exceeding max_entries
        std::thread::sleep(Duration::from_millis(5));
        cache.insert("c".to_string(), 3);
        assert_eq!(cache.get(&"c".to_string()), Some(3));
        assert!(cache.get(&"a".to_string()).is_none() || cache.get(&"b".to_string()).is_none());

        // Clear removes everything
        cache.clear();
        assert_eq!(cache.get(&"c".to_string()), None);

        // Expires after TTL
        cache.insert("x".to_string(), 99);
        assert_eq!(cache.get(&"x".to_string()), Some(99));
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(cache.get(&"x".to_string()), None);
    }

    #[test]
    fn stremio_prune_policy_clears_when_manifest_has_zero_catalogs() {
        // Manifest explicitly lists 0 catalogs (e.g. all sources disabled or stream-only)
        assert!(should_prune_stremio_items(0, 0, 0));
        // All declared catalogs succeeded and returned items
        assert!(should_prune_stremio_items(4, 4, 120));
        // Partial catalog failure keeps cached items
        assert!(!should_prune_stremio_items(4, 3, 90));
        // Declared catalogs unexpectedly all returned 0 items — guard against transient outage
        assert!(!should_prune_stremio_items(4, 4, 0));
    }

    #[test]
    fn default_catalog_seed_policy_respects_opt_out_and_existing_catalogs() {
        let mk_repo = |id: &str, url: Option<&str>| RepositorySummary {
            id: id.to_string(),
            name: id.to_string(),
            description: String::new(),
            author: None,
            source_type: "stremio".to_string(),
            source_url: url.map(ToString::to_string),
            enabled: true,
            item_count: 0,
            updated_at: None,
            last_synced_at: None,
        };

        // Fresh install with no repos -> seed
        assert!(should_seed_default_catalog(false, 0, &[]));
        // Only stream-only addon installed (0 catalog items) -> seed
        assert!(should_seed_default_catalog(
            false,
            0,
            &[mk_repo(
                "stremio-org-flickystream-addon",
                Some("https://flixnest.app/flix-streams/manifest.json")
            )]
        ));
        // Already seeded (e.g. user removed Cinemeta) -> do not re-seed
        assert!(!should_seed_default_catalog(true, 0, &[]));
        // Existing catalog already populated -> do not clutter Home screen
        assert!(!should_seed_default_catalog(false, 50, &[]));
        // Cinemeta already installed (even disabled / 0 items) -> do not duplicate
        assert!(!should_seed_default_catalog(
            false,
            0,
            &[mk_repo(DEFAULT_CATALOG_REPO_ID, None)]
        ));
    }

    #[test]
    fn merge_fallback_sources_clears_or_preserves_skipped_p2p_count() {
        use crate::models::{QualityBadge, StreamType};
        // Fallback succeeds -> replaces empty sources and clears skipped P2P count
        let mut sources = Vec::new();
        let mut skipped = 105usize;
        let fallback = vec![StreamSource {
            label: "Fallback 1080p".to_string(),
            url: "https://cdn.example.com/movie.m3u8".to_string(),
            stream_type: StreamType::Hls,
            quality: QualityBadge::Fhd1080p,
            headers: None,
            subtitles: None,
        }];
        merge_fallback_sources(&mut sources, &mut skipped, fallback);
        assert_eq!(sources.len(), 1);
        assert_eq!(skipped, 0);

        // Fallback returns nothing -> preserves skipped P2P count for UI banner
        let mut empty_sources = Vec::new();
        let mut preserved_skipped = 105usize;
        merge_fallback_sources(&mut empty_sources, &mut preserved_skipped, Vec::new());
        assert!(empty_sources.is_empty());
        assert_eq!(preserved_skipped, 105);
    }

    #[test]
    fn builds_cross_source_stremio_video_id_for_movies_and_episodes() {
        assert_eq!(build_cross_source_video_id(Some("tt1234567"), None, None), None);
        assert_eq!(
            build_cross_source_video_id(Some("tt1234567"), Some(2), Some(5)),
            Some("tt1234567:2:5".to_string())
        );
        assert_eq!(
            build_cross_source_video_id(None, Some(1), Some(3)),
            Some("title:1:3".to_string())
        );
        assert_eq!(
            build_cross_source_video_id(Some("invalid"), None, Some(7)),
            Some("title:1:7".to_string())
        );
    }
}
