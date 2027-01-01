use crate::error::AppError;
use crate::models::{
    AppSettings, AppSettingsPatch, AspectRatio, CatalogItem, CatalogPage, EpisodeDetail,
    ExternalIds, LibrarySnapshot, MediaCategory, MediaDetail, MediaItem, PluginRepository, QualityBadge,
    RepositorySummary, SeasonDetail, SimklListItem, SimklStatus, StorageDiagnostics, StreamSource,
    StreamType, SubtitleTrack, SyncProgressItem, WatchHistoryEntry,
};
use crate::repo::validate_repository_with_options;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub const SEARCH_CACHE_SECTION: &str = "__search_cache__";

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    db_path: String,
    portable_mode: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PersistedNuvioHealth {
    pub successes: u32,
    pub consecutive_failures: u32,
    pub attempts: u32,
    pub last_status: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct QueuedSyncAction {
    pub id: i64,
    pub action_type: String,
    pub payload_json: String,
    pub attempts: i64,
}

impl Database {
    pub fn open(app_data_dir: &Path) -> Result<Self, AppError> {
        let (db_file, portable_mode) = resolve_db_path(app_data_dir);
        if let Some(parent) = db_file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| AppError::StorageError {
                message: format!("Failed to create data directory: {e}"),
            })?;
        }

        let conn = Connection::open(&db_file)?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: db_file.to_string_lossy().to_string(),
            portable_mode,
        };
        db.init_schema()?;
        let _ = db.remove_repo("winstream-demo");
        let _ = db.prune_search_cache(200);
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, AppError> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: ":memory:".to_string(),
            portable_mode: false,
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA temp_store = MEMORY;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS repositories (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL,
                author TEXT,
                source_type TEXT NOT NULL,
                source_url TEXT,
                enabled INTEGER NOT NULL DEFAULT 1,
                updated_at TEXT,
                last_synced_at TEXT,
                raw_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS media_items (
                plugin_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                title TEXT NOT NULL,
                category TEXT NOT NULL,
                description TEXT,
                poster_url TEXT,
                aspect_ratio TEXT NOT NULL,
                quality TEXT NOT NULL,
                stream_type TEXT NOT NULL,
                stream_url TEXT,
                year INTEGER,
                duration_label TEXT,
                simkl_id INTEGER,
                imdb_id TEXT,
                tmdb_id INTEGER,
                mal_id INTEGER,
                section TEXT,
                backdrop_url TEXT,
                rating TEXT,
                genres_json TEXT,
                audio_languages_json TEXT,
                stremio_type TEXT,
                sort_order INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (plugin_id, item_id),
                FOREIGN KEY (plugin_id) REFERENCES repositories(id) ON DELETE CASCADE
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS media_items_fts USING fts5(
                plugin_id UNINDEXED,
                item_id UNINDEXED,
                title,
                description,
                quality,
                plugin_name
            );

            CREATE TABLE IF NOT EXISTS episodes (
                plugin_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                season_num INTEGER NOT NULL,
                episode_num INTEGER NOT NULL,
                season_title TEXT,
                title TEXT NOT NULL,
                duration_label TEXT,
                stream_type TEXT NOT NULL,
                stream_url TEXT,
                quality TEXT NOT NULL,
                PRIMARY KEY (plugin_id, item_id, season_num, episode_num),
                FOREIGN KEY (plugin_id, item_id) REFERENCES media_items(plugin_id, item_id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS stream_sources (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                plugin_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                season_num INTEGER,
                episode_num INTEGER,
                label TEXT NOT NULL,
                url TEXT NOT NULL,
                stream_type TEXT NOT NULL,
                quality TEXT NOT NULL,
                headers_json TEXT,
                subtitles_json TEXT,
                FOREIGN KEY (plugin_id, item_id) REFERENCES media_items(plugin_id, item_id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS favorites (
                plugin_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                created_at TEXT NOT NULL,
                PRIMARY KEY (plugin_id, item_id),
                FOREIGN KEY (plugin_id, item_id) REFERENCES media_items(plugin_id, item_id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS watch_history (
                id TEXT PRIMARY KEY,
                plugin_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                episode_key TEXT NOT NULL DEFAULT '',
                title TEXT NOT NULL,
                episode_title TEXT,
                stream_url TEXT NOT NULL,
                stream_type TEXT NOT NULL,
                quality TEXT NOT NULL,
                category TEXT NOT NULL,
                poster_url TEXT,
                position_secs REAL NOT NULL DEFAULT 0,
                duration_secs REAL NOT NULL DEFAULT 0,
                completed INTEGER NOT NULL DEFAULT 0,
                played_at TEXT NOT NULL,
                UNIQUE(plugin_id, item_id, episode_key)
            );

            CREATE TABLE IF NOT EXISTS simkl_list_items (
                simkl_id INTEGER NOT NULL,
                media_type TEXT NOT NULL,
                status TEXT NOT NULL,
                title TEXT NOT NULL,
                year INTEGER,
                poster_url TEXT,
                imdb_id TEXT,
                tmdb_id INTEGER,
                mal_id INTEGER,
                watched_episodes INTEGER NOT NULL DEFAULT 0,
                total_episodes INTEGER,
                updated_at TEXT,
                PRIMARY KEY (simkl_id, media_type)
            );

            CREATE TABLE IF NOT EXISTS sync_queue (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                provider TEXT NOT NULL,
                action_type TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                next_retry_at TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS synced_playlists (
                id TEXT PRIMARY KEY,
                profile_id TEXT NOT NULL,
                playlist_name TEXT NOT NULL,
                provider_id TEXT NOT NULL,
                media_id TEXT NOT NULL,
                title TEXT NOT NULL,
                poster_url TEXT,
                media_type TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                deleted_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_synced_playlists_profile
                ON synced_playlists(profile_id, updated_at);

            CREATE TABLE IF NOT EXISTS sync_profiles_cache (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                avatar_color TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                deleted_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS external_id_cache (
                cache_key TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS nuvio_plugin_health (
                plugin_id TEXT PRIMARY KEY,
                successes INTEGER NOT NULL DEFAULT 0,
                consecutive_failures INTEGER NOT NULL DEFAULT 0,
                attempts INTEGER NOT NULL DEFAULT 0,
                last_status TEXT,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS downloads (
                id TEXT PRIMARY KEY,
                plugin_id TEXT NOT NULL,
                plugin_name TEXT NOT NULL,
                item_id TEXT NOT NULL,
                episode_key TEXT,
                title TEXT NOT NULL,
                episode_title TEXT,
                category TEXT NOT NULL,
                poster_url TEXT,
                source_url TEXT NOT NULL,
                file_path TEXT NOT NULL,
                total_bytes INTEGER NOT NULL DEFAULT 0,
                downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                error_msg TEXT,
                headers_json TEXT,
                created_at INTEGER NOT NULL
            );
            ",
        )?;
        ensure_media_items_columns(&conn)?;
        ensure_watch_history_columns(&conn)?;
        Ok(())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, AppError> {
        self.conn.lock().map_err(|e| AppError::StorageError {
            message: format!("Database lock poisoned: {e}"),
        })
    }

    pub fn add_parsed_repository(
        &self,
        repo: &PluginRepository,
        source_type: &str,
        source_url: Option<String>,
        raw_json: &str,
    ) -> Result<RepositorySummary, AppError> {
        validate_repository_with_options(repo, source_type == "stremio")?;
        self.upsert_repository(repo, source_type, source_url, raw_json, true, true, true)
    }

    pub fn refresh_parsed_repository_with_options(
        &self,
        repo_id: &str,
        repo: &PluginRepository,
        source_type: &str,
        source_url: Option<String>,
        raw_json: &str,
        prune_missing: bool,
    ) -> Result<RepositorySummary, AppError> {
        validate_repository_with_options(repo, source_type == "stremio")?;
        if repo.id != repo_id {
            return Err(AppError::RepoValidationFailed {
                message: format!(
                    "Remote manifest id '{}' does not match installed repository '{}'",
                    repo.id, repo_id
                ),
            });
        }
        let existing = self.list_repositories()?.into_iter().find(|r| r.id == repo_id);
        let (existing_type, existing_url, enabled) = match existing {
            Some(r) => (r.source_type, r.source_url, r.enabled),
            None => (source_type.to_string(), source_url.clone(), true),
        };
        let final_type = if existing_type.is_empty() {
            source_type.to_string()
        } else {
            existing_type
        };
        self.upsert_repository(
            repo,
            &final_type,
            source_url.or(existing_url),
            raw_json,
            enabled,
            false,
            prune_missing,
        )
    }

    pub fn get_repo_source_type(&self, repo_id: &str) -> Result<Option<String>, AppError> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT source_type FROM repositories WHERE id = ?1",
            params![repo_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppError::from)
    }

    pub fn list_enabled_stremio_manifests(&self) -> Result<Vec<(String, String, String)>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, COALESCE(source_url, ''), raw_json
             FROM repositories
             WHERE enabled = 1 AND source_type = 'stremio'
             ORDER BY name COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn get_episode_progress_map(
        &self,
        plugin_id: &str,
        item_id: &str,
    ) -> Result<HashMap<String, (f64, f64, bool)>, AppError> {
        let conn = self.lock()?;
        query_episode_progress_map_conn(&conn, plugin_id, item_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_repository(
        &self,
        repo: &PluginRepository,
        source_type: &str,
        source_url: Option<String>,
        raw_json: &str,
        enabled: bool,
        fail_on_conflict: bool,
        prune_missing: bool,
    ) -> Result<RepositorySummary, AppError> {
        struct ExistingItemMeta {
            genres: Vec<String>,
            audio_languages: Vec<String>,
            imdb_id: Option<String>,
        }

        let mut conn = self.lock()?;
        if fail_on_conflict {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT id FROM repositories WHERE id = ?1",
                    params![repo.id],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_some() {
                return Err(AppError::RepoConflict {
                    repo_id: repo.id.clone(),
                });
            }
        }

        let now = Utc::now().to_rfc3339();
        let tx = conn.transaction()?;

        let mut existing_map: HashMap<String, ExistingItemMeta> = HashMap::new();
        let mut existing_order: Vec<String> = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT item_id, genres_json, audio_languages_json, imdb_id
                 FROM media_items
                 WHERE plugin_id = ?1",
            )?;
            let rows = stmt.query_map(params![repo.id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })?;
            for r in rows {
                let (item_id, g_json, l_json, imdb_id) = r?;
                let genres = g_json
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
                    .unwrap_or_default();
                let audio_languages = l_json
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
                    .unwrap_or_default();
                existing_order.push(item_id.clone());
                existing_map.insert(
                    item_id,
                    ExistingItemMeta {
                        genres,
                        audio_languages,
                        imdb_id,
                    },
                );
            }
        }

        tx.execute(
            "INSERT INTO repositories (id, name, description, author, source_type, source_url, enabled, updated_at, last_synced_at, raw_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               description = excluded.description,
               author = excluded.author,
               source_type = excluded.source_type,
               source_url = excluded.source_url,
               enabled = excluded.enabled,
               updated_at = excluded.updated_at,
               last_synced_at = excluded.last_synced_at,
               raw_json = excluded.raw_json",
            params![
                repo.id,
                repo.name,
                repo.description,
                repo.author,
                source_type,
                source_url,
                if enabled { 1 } else { 0 },
                repo.updated_at,
                Some(now.clone()),
                raw_json
            ],
        )?;

        let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();

        for (sort_idx, item) in repo.items.iter().enumerate() {
            seen_ids.insert(item.id.clone());
            let prev = existing_map.get(&item.id);
            let (default_type, default_url, default_quality) = resolve_primary_stream(item);
            let ext = item.external_ids.as_ref();

            let prev_genres = prev.map(|p| p.genres.as_slice()).unwrap_or(&[]);
            let effective_genres = if !prune_missing || item.genres.is_empty() {
                merge_unique_languages(prev_genres, &item.genres)
            } else {
                item.genres.clone()
            };
            let genres_json = if effective_genres.is_empty() {
                None
            } else {
                serde_json::to_string(&effective_genres).ok()
            };

            let prev_langs = prev.map(|p| p.audio_languages.as_slice()).unwrap_or(&[]);
            let merged_langs = merge_unique_languages(prev_langs, &item.audio_languages);
            let audio_languages_json = if merged_langs.is_empty() {
                None
            } else {
                serde_json::to_string(&merged_langs).ok()
            };

            let effective_imdb = ext
                .and_then(|e| e.imdb_id.clone())
                .or_else(|| prev.and_then(|p| p.imdb_id.clone()));

            let initial_is_anime: Option<i64> = if item.category == MediaCategory::Anime
                || ext.and_then(|e| e.mal_id).is_some()
                || effective_genres
                    .iter()
                    .any(|g| g.to_ascii_lowercase().contains("anime"))
            {
                Some(1)
            } else {
                None
            };

            tx.execute(
                "INSERT INTO media_items (
                    plugin_id, item_id, title, category, description, poster_url, aspect_ratio,
                    quality, stream_type, stream_url, year, duration_label,
                    simkl_id, imdb_id, tmdb_id, mal_id,
                    section, backdrop_url, rating, genres_json, audio_languages_json, sort_order, stremio_type, is_anime
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
                ON CONFLICT(plugin_id, item_id) DO UPDATE SET
                    title = excluded.title,
                    category = excluded.category,
                    description = COALESCE(excluded.description, media_items.description),
                    poster_url = COALESCE(excluded.poster_url, media_items.poster_url),
                    aspect_ratio = excluded.aspect_ratio,
                    quality = excluded.quality,
                    stream_type = excluded.stream_type,
                    stream_url = COALESCE(excluded.stream_url, media_items.stream_url),
                    year = COALESCE(excluded.year, media_items.year),
                    duration_label = COALESCE(excluded.duration_label, media_items.duration_label),
                    simkl_id = COALESCE(excluded.simkl_id, media_items.simkl_id),
                    imdb_id = COALESCE(excluded.imdb_id, media_items.imdb_id),
                    tmdb_id = COALESCE(excluded.tmdb_id, media_items.tmdb_id),
                    mal_id = COALESCE(excluded.mal_id, media_items.mal_id),
                    section = COALESCE(excluded.section, media_items.section),
                    backdrop_url = COALESCE(excluded.backdrop_url, media_items.backdrop_url),
                    rating = COALESCE(excluded.rating, media_items.rating),
                    genres_json = COALESCE(excluded.genres_json, media_items.genres_json),
                    audio_languages_json = COALESCE(excluded.audio_languages_json, media_items.audio_languages_json),
                    sort_order = excluded.sort_order,
                    stremio_type = COALESCE(excluded.stremio_type, media_items.stremio_type),
                    is_anime = COALESCE(excluded.is_anime, media_items.is_anime)",
                params![
                    repo.id,
                    item.id,
                    item.title,
                    item.category.as_str(),
                    item.description,
                    item.poster_url,
                    item.aspect_ratio.as_str(),
                    default_quality.as_str(),
                    default_type.as_str(),
                    default_url,
                    item.year,
                    item.duration_label,
                    ext.and_then(|e| e.simkl_id).map(|v| v as i64),
                    effective_imdb,
                    ext.and_then(|e| e.tmdb_id).map(|v| v as i64),
                    ext.and_then(|e| e.mal_id).map(|v| v as i64),
                    item.section,
                    item.backdrop_url,
                    item.rating,
                    genres_json,
                    audio_languages_json,
                    sort_idx as i64,
                    item.stremio_type,
                    initial_is_anime,
                ],
            )?;

            tx.execute(
                "DELETE FROM stream_sources WHERE plugin_id = ?1 AND item_id = ?2",
                params![repo.id, item.id],
            )?;
            tx.execute(
                "DELETE FROM episodes WHERE plugin_id = ?1 AND item_id = ?2",
                params![repo.id, item.id],
            )?;

            if let Some(sources) = &item.sources {
                for src in sources {
                    insert_stream_source(&tx, &repo.id, &item.id, None, None, src)?;
                }
            } else if let (Some(url), Some(st)) = (&item.stream_url, item.stream_type) {
                let fallback_src = StreamSource {
                    label: format!("Primary ({})", item.quality.as_str()),
                    url: url.clone(),
                    stream_type: st,
                    quality: item.quality.clone(),
                    headers: None,
                    subtitles: None,
                };
                insert_stream_source(&tx, &repo.id, &item.id, None, None, &fallback_src)?;
            }

            if let Some(seasons) = &item.seasons {
                for season in seasons {
                    for ep in &season.episodes {
                        let ep_quality = ep.quality.clone().unwrap_or_else(|| {
                            ep.sources
                                .as_ref()
                                .and_then(|s| s.first())
                                .map(|s| s.quality.clone())
                                .unwrap_or_else(|| item.quality.clone())
                        });
                        let ep_type = ep.stream_type.unwrap_or_else(|| {
                            ep.sources
                                .as_ref()
                                .and_then(|s| s.first())
                                .map(|s| s.stream_type)
                                .unwrap_or(StreamType::Hls)
                        });
                        let ep_url = ep.stream_url.clone().or_else(|| {
                            ep.sources.as_ref().and_then(|s| s.first()).map(|s| s.url.clone())
                        });

                        tx.execute(
                            "INSERT INTO episodes (
                                plugin_id, item_id, season_num, episode_num, season_title,
                                title, duration_label, stream_type, stream_url, quality
                            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                            params![
                                repo.id,
                                item.id,
                                season.season_number as i64,
                                ep.episode_number as i64,
                                season.title,
                                ep.title,
                                ep.duration_label,
                                ep_type.as_str(),
                                ep_url,
                                ep_quality.as_str(),
                            ],
                        )?;

                        if let Some(ep_sources) = &ep.sources {
                            for src in ep_sources {
                                insert_stream_source(
                                    &tx,
                                    &repo.id,
                                    &item.id,
                                    Some(season.season_number as i64),
                                    Some(ep.episode_number as i64),
                                    src,
                                )?;
                            }
                        } else if let (Some(url), Some(st)) = (&ep.stream_url, ep.stream_type) {
                            let fallback_src = StreamSource {
                                label: format!("Primary ({})", ep_quality.as_str()),
                                url: url.clone(),
                                stream_type: st,
                                quality: ep_quality.clone(),
                                headers: None,
                                subtitles: None,
                            };
                            insert_stream_source(
                                &tx,
                                &repo.id,
                                &item.id,
                                Some(season.season_number as i64),
                                Some(ep.episode_number as i64),
                                &fallback_src,
                            )?;
                        }
                    }
                }
            }
        }

        if prune_missing {
            for old_id in &existing_order {
                if !seen_ids.contains(old_id) {
                    tx.execute(
                        "DELETE FROM media_items WHERE plugin_id = ?1 AND item_id = ?2",
                        params![repo.id, old_id],
                    )?;
                }
            }
        }

        rebuild_fts(&tx)?;
        tx.commit()?;

        drop(conn);
        self.list_repositories()?
            .into_iter()
            .find(|r| r.id == repo.id)
            .ok_or_else(|| AppError::StorageError {
                message: "Saved repository not found after commit".to_string(),
            })
    }

    pub fn list_repositories(&self) -> Result<Vec<RepositorySummary>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT r.id, r.name, r.description, r.author, r.source_type, r.source_url,
                    r.enabled, r.updated_at, r.last_synced_at,
                    (SELECT COUNT(*) FROM media_items m WHERE m.plugin_id = r.id) AS item_count
             FROM repositories r
             ORDER BY r.name COLLATE NOCASE ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok(RepositorySummary {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                author: row.get(3)?,
                source_type: row.get(4)?,
                source_url: row.get(5)?,
                enabled: row.get::<_, i64>(6)? != 0,
                updated_at: row.get(7)?,
                last_synced_at: row.get(8)?,
                item_count: row.get::<_, i64>(9)? as usize,
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn get_repository_url(&self, repo_id: &str) -> Result<Option<String>, AppError> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT source_url FROM repositories WHERE id = ?1",
            params![repo_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppError::from)
    }

    pub fn toggle_repo(&self, repo_id: &str, enabled: bool) -> Result<(), AppError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE repositories SET enabled = ?1 WHERE id = ?2",
            params![if enabled { 1 } else { 0 }, repo_id],
        )?;
        rebuild_fts(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn remove_repo(&self, repo_id: &str) -> Result<(), AppError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM repositories WHERE id = ?1", params![repo_id])?;
        rebuild_fts(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn query_catalog(
        &self,
        query: &str,
        category: &str,
        limit: usize,
        offset: usize,
    ) -> Result<CatalogPage, AppError> {
        let conn = self.lock()?;
        let anime_flag: i64 = if category == "anime" { 1 } else { 0 };
        let cat_filter = match category {
            "movies" | "series" | "live" => Some(category),
            _ => None,
        };

        let trimmed_q = query.trim();
        let fts_expr = build_fts_query(trimmed_q);

        let mut items = Vec::new();
        if trimmed_q.is_empty() {
            let mut stmt = conn.prepare(
                "SELECT m.plugin_id, r.name, m.item_id, m.title, m.category, m.description,
                        m.poster_url, m.aspect_ratio, m.quality, m.stream_type, m.stream_url,
                        m.year, m.duration_label, m.simkl_id, m.imdb_id, m.tmdb_id, m.mal_id,
                        EXISTS(SELECT 1 FROM favorites f WHERE f.plugin_id = m.plugin_id AND f.item_id = m.item_id) AS is_fav,
                        m.section, m.backdrop_url, m.rating, m.genres_json, m.audio_languages_json, m.stremio_type
                 FROM media_items m
                 JOIN repositories r ON r.id = m.plugin_id
                 WHERE r.enabled = 1
                   AND COALESCE(m.section, '') != '__search_cache__'
                   AND (?1 IS NULL OR m.category = ?1)
                   AND (?2 = 0
                        OR m.is_anime = 1
                        OR m.category = 'anime'
                        OR lower(coalesce(m.genres_json, '')) LIKE '%anime%'
                        OR lower(coalesce(m.section, '')) LIKE '%anime%'
                        OR m.mal_id IS NOT NULL
                        OR (m.is_anime IS NULL AND (
                            lower(coalesce(m.genres_json, '')) LIKE '%animation%'
                            OR lower(coalesce(m.section, '')) LIKE '%animation%'
                        )))
                 ORDER BY r.name COLLATE NOCASE ASC, m.sort_order ASC
                 LIMIT ?3 OFFSET ?4",
            )?;
            let rows = stmt.query_map(
                params![cat_filter, anime_flag, limit as i64, offset as i64],
                map_catalog_row,
            )?;
            for row in rows {
                items.push(row?);
            }
        } else if let Some(expr) = fts_expr {
            let mut stmt = conn.prepare(
                "SELECT m.plugin_id, r.name, m.item_id, m.title, m.category, m.description,
                        m.poster_url, m.aspect_ratio, m.quality, m.stream_type, m.stream_url,
                        m.year, m.duration_label, m.simkl_id, m.imdb_id, m.tmdb_id, m.mal_id,
                        EXISTS(SELECT 1 FROM favorites f WHERE f.plugin_id = m.plugin_id AND f.item_id = m.item_id) AS is_fav,
                        m.section, m.backdrop_url, m.rating, m.genres_json, m.audio_languages_json, m.stremio_type
                 FROM media_items_fts fts
                 JOIN media_items m ON m.plugin_id = fts.plugin_id AND m.item_id = fts.item_id
                 JOIN repositories r ON r.id = m.plugin_id
                 WHERE media_items_fts MATCH ?1
                   AND r.enabled = 1
                   AND (?2 IS NULL OR m.category = ?2)
                   AND (?3 = 0
                        OR m.is_anime = 1
                        OR m.category = 'anime'
                        OR lower(coalesce(m.genres_json, '')) LIKE '%anime%'
                        OR lower(coalesce(m.section, '')) LIKE '%anime%'
                        OR m.mal_id IS NOT NULL
                        OR (m.is_anime IS NULL AND (
                            lower(coalesce(m.genres_json, '')) LIKE '%animation%'
                            OR lower(coalesce(m.section, '')) LIKE '%animation%'
                        )))
                 ORDER BY bm25(media_items_fts), m.title COLLATE NOCASE ASC
                 LIMIT ?4 OFFSET ?5",
            )?;
            let rows = stmt.query_map(
                params![expr, cat_filter, anime_flag, limit as i64, offset as i64],
                map_catalog_row,
            )?;
            for row in rows {
                items.push(row?);
            }
        } else {
            let like_pat = format!("%{}%", trimmed_q.to_lowercase());
            let mut stmt = conn.prepare(
                "SELECT m.plugin_id, r.name, m.item_id, m.title, m.category, m.description,
                        m.poster_url, m.aspect_ratio, m.quality, m.stream_type, m.stream_url,
                        m.year, m.duration_label, m.simkl_id, m.imdb_id, m.tmdb_id, m.mal_id,
                        EXISTS(SELECT 1 FROM favorites f WHERE f.plugin_id = m.plugin_id AND f.item_id = m.item_id) AS is_fav,
                        m.section, m.backdrop_url, m.rating, m.genres_json, m.audio_languages_json, m.stremio_type
                 FROM media_items m
                 JOIN repositories r ON r.id = m.plugin_id
                 WHERE r.enabled = 1
                   AND COALESCE(m.section, '') != '__search_cache__'
                   AND (?1 IS NULL OR m.category = ?1)
                   AND (?2 = 0
                        OR m.is_anime = 1
                        OR m.category = 'anime'
                        OR lower(coalesce(m.genres_json, '')) LIKE '%anime%'
                        OR lower(coalesce(m.section, '')) LIKE '%anime%'
                        OR m.mal_id IS NOT NULL
                        OR (m.is_anime IS NULL AND (
                            lower(coalesce(m.genres_json, '')) LIKE '%animation%'
                            OR lower(coalesce(m.section, '')) LIKE '%animation%'
                        )))
                   AND (lower(m.title) LIKE ?3 OR lower(coalesce(m.description, '')) LIKE ?3 OR lower(r.name) LIKE ?3)
                 ORDER BY m.title COLLATE NOCASE ASC
                 LIMIT ?4 OFFSET ?5",
            )?;
            let rows = stmt.query_map(
                params![cat_filter, anime_flag, like_pat, limit as i64, offset as i64],
                map_catalog_row,
            )?;
            for row in rows {
                items.push(row?);
            }
        }

        // Attach latest non-deleted watch progress in a single bulk query
        if !items.is_empty() {
            let latest_progress = query_all_latest_progress(&conn)?;
            for item in &mut items {
                if let Some((pos, dur, comp, ep_key)) =
                    latest_progress.get(&(item.plugin_id.clone(), item.item_id.clone()))
                {
                    item.progress_secs = Some(*pos);
                    item.duration_secs = Some(*dur);
                    item.completed = *comp;
                    item.episode_key = if ep_key.is_empty() {
                        None
                    } else {
                        Some(ep_key.clone())
                    };
                }
            }
        }

        let total = items.len();
        Ok(CatalogPage { items, total })
    }

    pub fn upsert_search_catalog_items(
        &self,
        entries: &[(String, String, MediaItem)],
    ) -> Result<Vec<CatalogItem>, AppError> {
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;

        let mut valid_repos: std::collections::HashSet<String> = std::collections::HashSet::new();
        {
            let mut stmt = tx.prepare("SELECT id FROM repositories WHERE enabled = 1")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            for row in rows {
                valid_repos.insert(row?);
            }
        }

        let mut inserted_refs: Vec<(String, String, MediaItem)> = Vec::new();
        for (plugin_id, plugin_name, item) in entries {
            if !valid_repos.contains(plugin_id) {
                continue;
            }
            let genres_json = if item.genres.is_empty() {
                None
            } else {
                serde_json::to_string(&item.genres).ok()
            };
            let audio_languages_json = if item.audio_languages.is_empty() {
                None
            } else {
                serde_json::to_string(&item.audio_languages).ok()
            };
            let ext = item.external_ids.as_ref();
            let effective_imdb = ext
                .and_then(|e| e.imdb_id.clone())
                .or_else(|| item.id.starts_with("tt").then(|| item.id.clone()));
            let initial_is_anime: Option<i64> = if item.category == MediaCategory::Anime
                || item
                    .genres
                    .iter()
                    .any(|g| g.to_ascii_lowercase().contains("anime"))
            {
                Some(1)
            } else {
                None
            };
            let default_type = item.stream_type.unwrap_or(StreamType::Hls);

            tx.execute(
                "INSERT INTO media_items (
                    plugin_id, item_id, title, category, description, poster_url, aspect_ratio,
                    quality, stream_type, stream_url, year, duration_label,
                    simkl_id, imdb_id, tmdb_id, mal_id,
                    section, backdrop_url, rating, genres_json, audio_languages_json, sort_order, stremio_type, is_anime
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
                ON CONFLICT(plugin_id, item_id) DO UPDATE SET
                    poster_url = COALESCE(media_items.poster_url, excluded.poster_url),
                    backdrop_url = COALESCE(media_items.backdrop_url, excluded.backdrop_url),
                    description = COALESCE(media_items.description, excluded.description),
                    year = COALESCE(media_items.year, excluded.year),
                    rating = COALESCE(media_items.rating, excluded.rating),
                    imdb_id = COALESCE(media_items.imdb_id, excluded.imdb_id),
                    tmdb_id = COALESCE(media_items.tmdb_id, excluded.tmdb_id),
                    stremio_type = COALESCE(media_items.stremio_type, excluded.stremio_type),
                    genres_json = COALESCE(media_items.genres_json, excluded.genres_json),
                    audio_languages_json = COALESCE(media_items.audio_languages_json, excluded.audio_languages_json),
                    is_anime = COALESCE(media_items.is_anime, excluded.is_anime)",
                params![
                    plugin_id,
                    item.id,
                    item.title,
                    item.category.as_str(),
                    item.description,
                    item.poster_url,
                    item.aspect_ratio.as_str(),
                    item.quality.as_str(),
                    default_type.as_str(),
                    item.stream_url,
                    item.year,
                    item.duration_label,
                    ext.and_then(|e| e.simkl_id).map(|v| v as i64),
                    effective_imdb,
                    ext.and_then(|e| e.tmdb_id).map(|v| v as i64),
                    ext.and_then(|e| e.mal_id).map(|v| v as i64),
                    SEARCH_CACHE_SECTION,
                    item.backdrop_url,
                    item.rating,
                    genres_json,
                    audio_languages_json,
                    999_999i64,
                    item.stremio_type,
                    initial_is_anime,
                ],
            )?;
            inserted_refs.push((plugin_id.clone(), plugin_name.clone(), item.clone()));
        }
        tx.commit()?;

        let mut fav_set: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        {
            let mut stmt = conn.prepare("SELECT plugin_id, item_id FROM favorites")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                fav_set.insert(row?);
            }
        }
        let latest_progress = query_all_latest_progress(&conn)?;

        let mut out = Vec::with_capacity(inserted_refs.len());
        for (plugin_id, plugin_name, item) in inserted_refs {
            let key = (plugin_id.clone(), item.id.clone());
            let is_favorite = fav_set.contains(&key);
            let (progress_secs, duration_secs, completed, episode_key) = latest_progress
                .get(&key)
                .map(|(p, d, c, ek)| {
                    (
                        Some(*p),
                        Some(*d),
                        *c,
                        (!ek.is_empty()).then(|| ek.clone()),
                    )
                })
                .unwrap_or((None, None, false, None));
            let ext = item.external_ids.unwrap_or_default();
            out.push(CatalogItem {
                plugin_id,
                plugin_name,
                item_id: item.id,
                title: item.title,
                category: item.category,
                description: item.description,
                poster_url: item.poster_url,
                aspect_ratio: item.aspect_ratio,
                quality: item.quality,
                stream_type: item.stream_type.unwrap_or(StreamType::Hls),
                stream_url: item.stream_url,
                year: item.year,
                duration_label: item.duration_label,
                external_ids: ext,
                is_favorite,
                progress_secs,
                duration_secs,
                completed,
                episode_key,
                section: None,
                backdrop_url: item.backdrop_url,
                rating: item.rating,
                genres: item.genres,
                audio_languages: item.audio_languages,
                stremio_type: item.stremio_type,
            });
        }
        Ok(out)
    }

    pub fn update_media_audio_languages(
        &self,
        plugin_id: &str,
        item_id: &str,
        incoming: &[String],
    ) -> Result<Vec<String>, AppError> {
        let conn = self.lock()?;
        let existing_raw: Option<String> = conn
            .query_row(
                "SELECT audio_languages_json FROM media_items WHERE plugin_id = ?1 AND item_id = ?2",
                params![plugin_id, item_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();

        let existing: Vec<String> = existing_raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
            .unwrap_or_default();

        let merged = merge_unique_languages(&existing, incoming);
        if merged != existing && !merged.is_empty() {
            if let Ok(json_str) = serde_json::to_string(&merged) {
                conn.execute(
                    "UPDATE media_items SET audio_languages_json = ?1 WHERE plugin_id = ?2 AND item_id = ?3",
                    params![json_str, plugin_id, item_id],
                )?;
            }
        }
        Ok(merged)
    }

    pub fn list_untagged_catalog_items(&self) -> Result<Vec<CatalogItem>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT m.plugin_id, r.name, m.item_id, m.title, m.category, m.description,
                    m.poster_url, m.aspect_ratio, m.quality, m.stream_type, m.stream_url,
                    m.year, m.duration_label, m.simkl_id, m.imdb_id, m.tmdb_id, m.mal_id,
                    EXISTS(SELECT 1 FROM favorites f WHERE f.plugin_id = m.plugin_id AND f.item_id = m.item_id) AS is_fav,
                    m.section, m.backdrop_url, m.rating, m.genres_json, m.audio_languages_json, m.stremio_type
             FROM media_items m
             JOIN repositories r ON r.id = m.plugin_id
             WHERE r.enabled = 1
               AND m.category != 'live'
               AND (m.audio_languages_json IS NULL OR m.audio_languages_json = '' OR m.audio_languages_json = '[]')
             ORDER BY m.sort_order ASC",
        )?;
        let rows = stmt.query_map([], map_catalog_row)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn update_media_enrichment(
        &self,
        plugin_id: &str,
        item_id: &str,
        incoming_langs: &[String],
        imdb_id: Option<&str>,
    ) -> Result<Vec<String>, AppError> {
        let merged = self.update_media_audio_languages(plugin_id, item_id, incoming_langs)?;
        if let Some(tt_id) = imdb_id.map(str::trim).filter(|s| s.starts_with("tt")) {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE media_items
                 SET imdb_id = ?1
                 WHERE plugin_id = ?2 AND item_id = ?3 AND (imdb_id IS NULL OR imdb_id = '')",
                params![tt_id, plugin_id, item_id],
            )?;
        }
        Ok(merged)
    }

    pub fn update_media_stremio_type(
        &self,
        plugin_id: &str,
        item_id: &str,
        stremio_type: &str,
    ) -> Result<(), AppError> {
        let trimmed = stremio_type.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let conn = self.lock()?;
        conn.execute(
            "UPDATE media_items SET stremio_type = ?1 WHERE plugin_id = ?2 AND item_id = ?3",
            params![trimmed, plugin_id, item_id],
        )?;
        Ok(())
    }

    pub fn update_media_anime_flag(
        &self,
        plugin_id: &str,
        item_id: &str,
        is_anime: bool,
    ) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE media_items SET is_anime = ?1 WHERE plugin_id = ?2 AND item_id = ?3",
            params![if is_anime { 1i64 } else { 0i64 }, plugin_id, item_id],
        )?;
        Ok(())
    }

    pub fn update_anime_flag_by_imdb(&self, imdb_id: &str, is_anime: bool) -> Result<(), AppError> {
        let trimmed = imdb_id.trim();
        if !trimmed.starts_with("tt") {
            return Ok(());
        }
        let conn = self.lock()?;
        conn.execute(
            "UPDATE media_items SET is_anime = ?1 WHERE imdb_id = ?2",
            params![if is_anime { 1i64 } else { 0i64 }, trimmed],
        )?;
        Ok(())
    }

    pub fn get_media_detail(&self, plugin_id: &str, item_id: &str) -> Result<MediaDetail, AppError> {
        let conn = self.lock()?;
        let mut item = conn
            .query_row(
                "SELECT m.plugin_id, r.name, m.item_id, m.title, m.category, m.description,
                        m.poster_url, m.aspect_ratio, m.quality, m.stream_type, m.stream_url,
                        m.year, m.duration_label, m.simkl_id, m.imdb_id, m.tmdb_id, m.mal_id,
                        EXISTS(SELECT 1 FROM favorites f WHERE f.plugin_id = m.plugin_id AND f.item_id = m.item_id) AS is_fav,
                        m.section, m.backdrop_url, m.rating, m.genres_json, m.audio_languages_json, m.stremio_type
                 FROM media_items m
                 JOIN repositories r ON r.id = m.plugin_id
                 WHERE m.plugin_id = ?1 AND m.item_id = ?2",
                params![plugin_id, item_id],
                map_catalog_row,
            )
            .optional()?
            .ok_or_else(|| AppError::StorageError {
                message: format!("Media item '{item_id}' not found in repository '{plugin_id}'"),
            })?;

        if let Some((pos, dur, comp, ep_key)) = query_latest_progress(&conn, plugin_id, item_id)? {
            item.progress_secs = Some(pos);
            item.duration_secs = Some(dur);
            item.completed = comp;
            item.episode_key = if ep_key.is_empty() { None } else { Some(ep_key) };
        }

        let (sources, mut ep_sources_map) =
            query_all_sources_for_item(&conn, plugin_id, item_id)?;
        let ep_progress_map = query_episode_progress_map_conn(&conn, plugin_id, item_id)?;

        let mut ep_stmt = conn.prepare(
            "SELECT season_num, episode_num, season_title, title, duration_label
             FROM episodes
             WHERE plugin_id = ?1 AND item_id = ?2
             ORDER BY season_num ASC, episode_num ASC",
        )?;
        let ep_rows = ep_stmt.query_map(params![plugin_id, item_id], |row| {
            Ok((
                row.get::<_, i64>(0)? as u32,
                row.get::<_, i64>(1)? as u32,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;

        let mut seasons_map: std::collections::BTreeMap<u32, (Option<String>, Vec<EpisodeDetail>)> =
            std::collections::BTreeMap::new();

        for row in ep_rows {
            let (season_num, ep_num, season_title, ep_title, duration_label) = row?;
            let episode_key = format!("S{season_num:02}E{ep_num:02}");
            let ep_sources = ep_sources_map
                .remove(&(season_num, ep_num))
                .unwrap_or_default();
            let (pos, dur, comp) = ep_progress_map
                .get(&episode_key)
                .copied()
                .unwrap_or((0.0, 0.0, false));
            let entry = seasons_map
                .entry(season_num)
                .or_insert_with(|| (season_title.clone(), Vec::new()));
            entry.1.push(EpisodeDetail {
                season_number: season_num,
                episode_number: ep_num,
                episode_key,
                title: ep_title,
                duration_label,
                sources: ep_sources,
                position_secs: pos,
                duration_secs: dur,
                completed: comp,
                stremio_video_id: None,
            });
        }

        let seasons = seasons_map
            .into_iter()
            .map(|(season_number, (title, episodes))| SeasonDetail {
                season_number,
                title,
                episodes,
            })
            .collect();

        let simkl_status = lookup_simkl_status(&conn, &item.external_ids, &item.title, item.year)?;

        Ok(MediaDetail {
            item,
            sources,
            seasons,
            simkl_status,
            stremio_type: None,
            skipped_p2p_count: 0,
            no_stream_addons_installed: false,
        })
    }

    pub fn toggle_favorite(&self, plugin_id: &str, item_id: &str) -> Result<bool, AppError> {
        let conn = self.lock()?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM favorites WHERE plugin_id = ?1 AND item_id = ?2",
                params![plugin_id, item_id],
                |row| row.get(0),
            )
            .optional()?;

        if exists.is_some() {
            conn.execute(
                "DELETE FROM favorites WHERE plugin_id = ?1 AND item_id = ?2",
                params![plugin_id, item_id],
            )?;
            Ok(false)
        } else {
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO favorites (plugin_id, item_id, created_at) VALUES (?1, ?2, ?3)",
                params![plugin_id, item_id, now],
            )?;
            Ok(true)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_history_launch(
        &self,
        plugin_id: &str,
        item_id: &str,
        episode_key: Option<&str>,
        title: &str,
        episode_title: Option<&str>,
        stream_url: &str,
        stream_type: StreamType,
        quality: &QualityBadge,
        category: MediaCategory,
        poster_url: Option<&str>,
        initial_pos: f64,
    ) -> Result<WatchHistoryEntry, AppError> {
        let conn = self.lock()?;
        let ep_key = episode_key.unwrap_or("");
        let (parsed_s, parsed_e) = parse_season_episode(ep_key);
        let existing: Option<(String, f64, f64, i64, Option<i64>, i64)> = conn
            .query_row(
                "SELECT id, position_secs, duration_secs, completed, deleted_at, updated_at
                 FROM watch_history
                 WHERE plugin_id = ?1 AND item_id = ?2 AND episode_key = ?3",
                params![plugin_id, item_id, ep_key],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .optional()?;

        let now_dt = Utc::now();
        let now = now_dt.to_rfc3339();
        let now_ms = now_dt.timestamp_millis();
        let (id, pos, dur, completed, next_updated_at) = match existing {
            Some((eid, prev_pos, prev_dur, prev_comp, prev_deleted, prev_updated)) => {
                let bumped = now_ms.max(prev_updated.saturating_add(1));
                if prev_deleted.is_some() {
                    (eid, initial_pos, 0.0, 0, bumped)
                } else {
                    let next_pos = if initial_pos > 0.0 {
                        initial_pos
                    } else if prev_comp != 0 {
                        0.0
                    } else {
                        prev_pos
                    };
                    (eid, next_pos, prev_dur, prev_comp, bumped)
                }
            }
            None => (Uuid::new_v4().to_string(), initial_pos, 0.0, 0, now_ms),
        };

        conn.execute(
            "INSERT INTO watch_history (
                id, plugin_id, item_id, episode_key, title, episode_title,
                season_number, episode_number,
                stream_url, stream_type, quality, category, poster_url,
                position_secs, duration_secs, completed, played_at,
                updated_at, deleted_at, progress_dirty
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, NULL, 1)
            ON CONFLICT(plugin_id, item_id, episode_key) DO UPDATE SET
                title = excluded.title,
                episode_title = excluded.episode_title,
                season_number = COALESCE(excluded.season_number, watch_history.season_number),
                episode_number = COALESCE(excluded.episode_number, watch_history.episode_number),
                stream_url = excluded.stream_url,
                stream_type = excluded.stream_type,
                quality = excluded.quality,
                category = excluded.category,
                poster_url = excluded.poster_url,
                position_secs = excluded.position_secs,
                duration_secs = excluded.duration_secs,
                completed = excluded.completed,
                played_at = excluded.played_at,
                updated_at = excluded.updated_at,
                deleted_at = NULL,
                progress_dirty = 1",
            params![
                id,
                plugin_id,
                item_id,
                ep_key,
                title,
                episode_title,
                parsed_s,
                parsed_e,
                stream_url,
                stream_type.as_str(),
                quality.as_str(),
                category.as_str(),
                poster_url,
                pos,
                dur,
                completed,
                now,
                next_updated_at,
            ],
        )?;

        drop(conn);
        self.list_history(200)?
            .into_iter()
            .find(|h| h.id == id)
            .ok_or_else(|| AppError::StorageError {
                message: "Watch history entry missing after insert".to_string(),
            })
    }

    pub fn set_history_episode_numbers(
        &self,
        plugin_id: &str,
        item_id: &str,
        episode_key: Option<&str>,
        season_number: Option<u32>,
        episode_number: Option<u32>,
    ) -> Result<(), AppError> {
        if season_number.is_none() && episode_number.is_none() {
            return Ok(());
        }
        let conn = self.lock()?;
        let ep_key = episode_key.unwrap_or("");
        conn.execute(
            "UPDATE watch_history
             SET season_number = COALESCE(?1, season_number),
                 episode_number = COALESCE(?2, episode_number)
             WHERE plugin_id = ?3 AND item_id = ?4 AND episode_key = ?5",
            params![
                season_number.map(i64::from),
                episode_number.map(i64::from),
                plugin_id,
                item_id,
                ep_key,
            ],
        )?;
        Ok(())
    }

    pub fn update_watch_progress(
        &self,
        plugin_id: &str,
        item_id: &str,
        episode_key: Option<&str>,
        position_secs: f64,
        duration_secs: f64,
        completed: bool,
    ) -> Result<(), AppError> {
        let conn = self.lock()?;
        let ep_key = episode_key.unwrap_or("");
        let now_dt = Utc::now();
        let now_rfc = now_dt.to_rfc3339();
        let now_ms = now_dt.timestamp_millis();
        conn.execute(
            "UPDATE watch_history
             SET position_secs = ?1,
                 duration_secs = CASE WHEN ?2 > 0 THEN ?2 ELSE duration_secs END,
                 completed = CASE WHEN ?3 = 1 THEN 1 ELSE completed END,
                 played_at = ?4,
                 updated_at = MAX(updated_at + 1, ?5),
                 deleted_at = NULL,
                 progress_dirty = 1
             WHERE plugin_id = ?6 AND item_id = ?7 AND episode_key = ?8",
            params![
                position_secs.max(0.0),
                duration_secs.max(0.0),
                if completed { 1 } else { 0 },
                now_rfc,
                now_ms,
                plugin_id,
                item_id,
                ep_key
            ],
        )?;
        Ok(())
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<WatchHistoryEntry>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT h.id, h.plugin_id, COALESCE(r.name, h.plugin_id) AS plugin_name,
                    h.item_id, h.episode_key, h.title, h.episode_title,
                    h.stream_url, h.stream_type, h.quality, h.category, h.poster_url,
                    h.position_secs, h.duration_secs, h.completed, h.played_at,
                    h.season_number, h.episode_number
             FROM watch_history h
             LEFT JOIN repositories r ON r.id = h.plugin_id
             WHERE h.deleted_at IS NULL
             ORDER BY h.played_at DESC
             LIMIT ?1",
        )?;

        let rows = stmt.query_map(params![limit as i64], |row| {
            let ep_key: String = row.get(4)?;
            let st: String = row.get(8)?;
            let q: String = row.get(9)?;
            let cat: String = row.get(10)?;
            let season_i64: Option<i64> = row.get(16)?;
            let episode_i64: Option<i64> = row.get(17)?;
            Ok(WatchHistoryEntry {
                id: row.get(0)?,
                plugin_id: row.get(1)?,
                plugin_name: row.get(2)?,
                item_id: row.get(3)?,
                episode_key: if ep_key.is_empty() { None } else { Some(ep_key) },
                title: row.get(5)?,
                episode_title: row.get(6)?,
                season_number: season_i64.and_then(|v| u32::try_from(v).ok()),
                episode_number: episode_i64.and_then(|v| u32::try_from(v).ok()),
                stream_url: row.get(7)?,
                stream_type: StreamType::from_db(&st),
                quality: QualityBadge::from_db(&q),
                category: MediaCategory::from_db(&cat),
                poster_url: row.get(11)?,
                position_secs: row.get(12)?,
                duration_secs: row.get(13)?,
                completed: row.get::<_, i64>(14)? != 0,
                played_at: row.get(15)?,
            })
        })?;

        let mut list = Vec::new();
        for row in rows {
            list.push(row?);
        }
        Ok(list)
    }

    pub fn remove_history_entry(&self, history_id: &str) -> Result<(), AppError> {
        let conn = self.lock()?;
        let now_ms = Utc::now().timestamp_millis();
        conn.execute(
            "UPDATE watch_history
             SET deleted_at = MAX(updated_at + 1, ?1),
                 updated_at = MAX(updated_at + 1, ?1),
                 progress_dirty = 1
             WHERE id = ?2",
            params![now_ms, history_id],
        )?;
        Ok(())
    }

    pub fn clear_watch_history(&self) -> Result<(), AppError> {
        let conn = self.lock()?;
        let now_ms = Utc::now().timestamp_millis();
        conn.execute(
            "UPDATE watch_history
             SET deleted_at = MAX(updated_at + 1, ?1),
                 updated_at = MAX(updated_at + 1, ?1),
                 progress_dirty = 1
             WHERE deleted_at IS NULL",
            params![now_ms],
        )?;
        Ok(())
    }

    pub fn list_pending_watch_progress(
        &self,
        profile_id: &str,
        include_all: bool,
    ) -> Result<Vec<SyncProgressItem>, AppError> {
        let conn = self.lock()?;
        let sql = if include_all {
            "SELECT id, plugin_id, item_id, episode_key, title, episode_title,
                    season_number, episode_number, stream_type, quality, category,
                    poster_url, position_secs, duration_secs, completed,
                    updated_at, deleted_at
             FROM watch_history
             ORDER BY updated_at DESC
             LIMIT 500"
        } else {
            "SELECT id, plugin_id, item_id, episode_key, title, episode_title,
                    season_number, episode_number, stream_type, quality, category,
                    poster_url, position_secs, duration_secs, completed,
                    updated_at, deleted_at
             FROM watch_history
             WHERE progress_dirty = 1
             ORDER BY updated_at DESC
             LIMIT 500"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| {
            let season_i64: Option<i64> = row.get(6)?;
            let episode_i64: Option<i64> = row.get(7)?;
            Ok(SyncProgressItem {
                id: row.get(0)?,
                profile_id: profile_id.to_string(),
                plugin_id: row.get(1)?,
                item_id: row.get(2)?,
                episode_key: row.get(3)?,
                title: row.get(4)?,
                episode_title: row.get(5)?,
                season_number: season_i64.and_then(|v| u32::try_from(v).ok()),
                episode_number: episode_i64.and_then(|v| u32::try_from(v).ok()),
                stream_type: row.get(8)?,
                quality: row.get(9)?,
                category: row.get(10)?,
                poster_url: row.get(11)?,
                position_secs: row.get(12)?,
                duration_secs: row.get(13)?,
                completed: row.get::<_, i64>(14)? != 0,
                updated_at: row.get(15)?,
                deleted_at: row.get(16)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn mark_watch_progress_synced(&self, acked: &[(String, i64)]) -> Result<(), AppError> {
        if acked.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "UPDATE watch_history SET progress_dirty = 0
                 WHERE id = ?1 AND updated_at <= ?2",
            )?;
            for (id, updated_at) in acked {
                stmt.execute(params![id, updated_at])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn merge_remote_watch_progress(
        &self,
        items: &[SyncProgressItem],
    ) -> Result<usize, AppError> {
        if items.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut applied = 0usize;

        for remote in items {
            let local_updated: Option<i64> = tx
                .query_row(
                    "SELECT updated_at FROM watch_history
                     WHERE plugin_id = ?1 AND item_id = ?2 AND episode_key = ?3",
                    params![remote.plugin_id, remote.item_id, remote.episode_key],
                    |row| row.get(0),
                )
                .optional()?;

            if let Some(prev_updated) = local_updated {
                if remote.updated_at < prev_updated {
                    continue;
                }
            }

            let played_at = chrono::DateTime::from_timestamp_millis(remote.updated_at)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_else(|| Utc::now().to_rfc3339());
            let row_id = if remote.id.trim().is_empty() {
                Uuid::new_v4().to_string()
            } else {
                remote.id.clone()
            };
            let (parsed_s, parsed_e) = parse_season_episode(&remote.episode_key);
            let season_num = remote.season_number.map(i64::from).or(parsed_s);
            let episode_num = remote.episode_number.map(i64::from).or(parsed_e);

            tx.execute(
                "INSERT INTO watch_history (
                    id, plugin_id, item_id, episode_key, title, episode_title,
                    season_number, episode_number, stream_url, stream_type,
                    quality, category, poster_url, position_secs, duration_secs,
                    completed, played_at, updated_at, deleted_at, progress_dirty
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '', ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, 0)
                ON CONFLICT(plugin_id, item_id, episode_key) DO UPDATE SET
                    title = excluded.title,
                    episode_title = COALESCE(excluded.episode_title, watch_history.episode_title),
                    season_number = COALESCE(excluded.season_number, watch_history.season_number),
                    episode_number = COALESCE(excluded.episode_number, watch_history.episode_number),
                    stream_type = excluded.stream_type,
                    quality = excluded.quality,
                    category = excluded.category,
                    poster_url = COALESCE(excluded.poster_url, watch_history.poster_url),
                    position_secs = excluded.position_secs,
                    duration_secs = CASE
                        WHEN excluded.duration_secs > 0 THEN excluded.duration_secs
                        ELSE watch_history.duration_secs
                    END,
                    completed = excluded.completed,
                    played_at = excluded.played_at,
                    updated_at = excluded.updated_at,
                    deleted_at = excluded.deleted_at,
                    progress_dirty = 0",
                params![
                    row_id,
                    remote.plugin_id,
                    remote.item_id,
                    remote.episode_key,
                    remote.title,
                    remote.episode_title,
                    season_num,
                    episode_num,
                    remote.stream_type,
                    remote.quality,
                    remote.category,
                    remote.poster_url,
                    remote.position_secs.max(0.0),
                    remote.duration_secs.max(0.0),
                    if remote.completed { 1 } else { 0 },
                    played_at,
                    remote.updated_at,
                    remote.deleted_at,
                ],
            )?;
            applied += 1;
        }

        tx.commit()?;
        Ok(applied)
    }

    pub fn replace_simkl_items(
        &self,
        items: &[SimklListItem],
        full_replace: bool,
    ) -> Result<(), AppError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        if full_replace {
            tx.execute("DELETE FROM simkl_list_items", [])?;
        }
        for item in items {
            tx.execute(
                "INSERT INTO simkl_list_items (
                    simkl_id, media_type, status, title, year, poster_url,
                    imdb_id, tmdb_id, mal_id, watched_episodes, total_episodes, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(simkl_id, media_type) DO UPDATE SET
                    status = excluded.status,
                    title = excluded.title,
                    year = excluded.year,
                    poster_url = excluded.poster_url,
                    imdb_id = excluded.imdb_id,
                    tmdb_id = excluded.tmdb_id,
                    mal_id = excluded.mal_id,
                    watched_episodes = excluded.watched_episodes,
                    total_episodes = excluded.total_episodes,
                    updated_at = excluded.updated_at",
                params![
                    item.simkl_id as i64,
                    item.media_type,
                    item.status.as_str(),
                    item.title,
                    item.year,
                    item.poster_url,
                    item.imdb_id,
                    item.tmdb_id.map(|v| v as i64),
                    item.mal_id.map(|v| v as i64),
                    item.watched_episodes as i64,
                    item.total_episodes.map(|v| v as i64),
                    item.updated_at,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_simkl_single(
        &self,
        simkl_id: u64,
        media_type: &str,
        status: SimklStatus,
        title: &str,
        year: Option<i32>,
        ids: &ExternalIds,
    ) -> Result<(), AppError> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO simkl_list_items (
                simkl_id, media_type, status, title, year, poster_url,
                imdb_id, tmdb_id, mal_id, watched_episodes, total_episodes, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, ?8, 0, NULL, ?9)
            ON CONFLICT(simkl_id, media_type) DO UPDATE SET
                status = excluded.status,
                updated_at = excluded.updated_at",
            params![
                simkl_id as i64,
                media_type,
                status.as_str(),
                title,
                year,
                ids.imdb_id,
                ids.tmdb_id.map(|v| v as i64),
                ids.mal_id.map(|v| v as i64),
                now,
            ],
        )?;
        Ok(())
    }

    pub fn clear_simkl_cache(&self) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM simkl_list_items", [])?;
        conn.execute("DELETE FROM sync_queue WHERE provider = 'simkl'", [])?;
        conn.execute(
            "DELETE FROM app_settings WHERE key IN ('simkl_username', 'simkl_last_synced', 'simkl_last_activities')",
            [],
        )?;
        Ok(())
    }

    pub fn get_library_snapshot(&self) -> Result<LibrarySnapshot, AppError> {
        let catalog = self.query_catalog("", "all", 10_000, 0)?.items;
        let favorites: Vec<CatalogItem> = catalog.iter().filter(|c| c.is_favorite).cloned().collect();

        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT simkl_id, media_type, status, title, year, poster_url,
                    imdb_id, tmdb_id, mal_id, watched_episodes, total_episodes, updated_at
             FROM simkl_list_items
             ORDER BY COALESCE(updated_at, '') DESC, title COLLATE NOCASE ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            let status_str: String = row.get(2)?;
            Ok(SimklListItem {
                simkl_id: row.get::<_, i64>(0)? as u64,
                media_type: row.get(1)?,
                status: SimklStatus::from_str(&status_str).unwrap_or(SimklStatus::PlanToWatch),
                title: row.get(3)?,
                year: row.get(4)?,
                poster_url: row.get(5)?,
                imdb_id: row.get(6)?,
                tmdb_id: row.get::<_, Option<i64>>(7)?.map(|v| v as u64),
                mal_id: row.get::<_, Option<i64>>(8)?.map(|v| v as u64),
                watched_episodes: row.get::<_, i64>(9)? as u32,
                total_episodes: row.get::<_, Option<i64>>(10)?.map(|v| v as u32),
                updated_at: row.get(11)?,
                matched_item: None,
            })
        })?;

        let lookup_index = CatalogLookupIndex::new(&catalog);
        let mut simkl_items = Vec::new();
        for row in rows {
            let mut entry = row?;
            entry.matched_item = lookup_index.find(&entry);
            simkl_items.push(entry);
        }

        Ok(LibrarySnapshot {
            favorites,
            simkl_items,
        })
    }

    pub fn enqueue_sync_action(
        &self,
        provider: &str,
        action_type: &str,
        payload_json: &str,
    ) -> Result<(), AppError> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO sync_queue (provider, action_type, payload_json, attempts, next_retry_at, created_at)
             VALUES (?1, ?2, ?3, 0, ?4, ?4)",
            params![provider, action_type, payload_json, now],
        )?;
        Ok(())
    }

    pub fn list_sync_queue(&self, provider: &str) -> Result<Vec<QueuedSyncAction>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, action_type, payload_json, attempts
             FROM sync_queue
             WHERE provider = ?1
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![provider], |row| {
            Ok(QueuedSyncAction {
                id: row.get(0)?,
                action_type: row.get(1)?,
                payload_json: row.get(2)?,
                attempts: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_sync_queue_item(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM sync_queue WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn bump_sync_queue_attempt(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock()?;
        let next = (Utc::now() + chrono::Duration::minutes(2)).to_rfc3339();
        conn.execute(
            "UPDATE sync_queue SET attempts = attempts + 1, next_retry_at = ?1 WHERE id = ?2",
            params![next, id],
        )?;
        Ok(())
    }

    pub fn count_sync_queue(&self, provider: &str) -> Result<usize, AppError> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sync_queue WHERE provider = ?1",
            params![provider],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    pub fn get_settings(&self) -> Result<AppSettings, AppError> {
        match self.get_setting_raw("app_settings")? {
            Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn update_settings(&self, patch: AppSettingsPatch) -> Result<AppSettings, AppError> {
        let mut current = self.get_settings()?;
        if let Some(p) = patch.custom_mpv_path {
            current.custom_mpv_path = p.trim().to_string();
        }
        if let Some(ar) = patch.preferred_aspect_ratio {
            current.preferred_aspect_ratio = ar;
        }
        if let Some(t) = patch.scrobble_threshold {
            current.scrobble_threshold = t.clamp(50, 100);
        }
        if let Some(auto) = patch.auto_sync_simkl {
            current.auto_sync_simkl = auto;
        }
        if let Some(cid) = patch.simkl_client_id {
            current.simkl_client_id = cid.trim().to_string();
        }
        if let Some(dp) = patch.default_player {
            current.default_player = dp;
        }
        if let Some(ap) = patch.audio_preference {
            current.audio_preference = ap;
        }
        if let Some(audio_lang) = patch.preferred_audio_lang {
            let clean = audio_lang.trim().to_ascii_lowercase();
            current.preferred_audio_lang = if clean.is_empty() {
                "en".to_string()
            } else {
                clean.chars().take(16).collect()
            };
        }
        if let Some(sub_lang) = patch.preferred_subtitle_lang {
            let clean = sub_lang.trim().to_ascii_lowercase();
            current.preferred_subtitle_lang = if clean.is_empty() {
                "en".to_string()
            } else {
                clean.chars().take(16).collect()
            };
        }
        if let Some(q) = patch.preferred_quality {
            let clean = q.trim().to_ascii_lowercase();
            current.preferred_quality = match clean.as_str() {
                "4k" | "1080p" | "720p" | "sd" | "auto" => clean,
                _ => "auto".to_string(),
            };
        }
        if let Some(skip) = patch.auto_skip_intro {
            current.auto_skip_intro = skip;
        }
        if let Some(secs) = patch.manual_skip_secs {
            current.manual_skip_secs = secs.clamp(15, 300);
        }
        if let Some(dns) = patch.dns_mode {
            current.dns_mode = dns;
        }
        let json = serde_json::to_string(&current)?;
        self.set_setting_raw("app_settings", &json)?;
        Ok(current)
    }

    pub fn get_setting_raw(&self, key: &str) -> Result<Option<String>, AppError> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT value_json FROM app_settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppError::from)
    }

    pub fn set_setting_raw(&self, key: &str, value_json: &str) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_settings (key, value_json) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![key, value_json],
        )?;
        Ok(())
    }

    pub fn get_external_cache(&self, cache_key: &str) -> Result<Option<(String, i64)>, AppError> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT payload_json, updated_at FROM external_id_cache WHERE cache_key = ?1",
            params![cache_key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(AppError::from)
    }

    pub fn find_external_cache_by_prefix(&self, prefix: &str) -> Result<Option<String>, AppError> {
        let conn = self.lock()?;
        let pattern = format!("{prefix}%");
        conn.query_row(
            "SELECT payload_json FROM external_id_cache
             WHERE cache_key LIKE ?1 AND payload_json != 'null'
             ORDER BY updated_at DESC LIMIT 1",
            params![pattern],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppError::from)
    }

    pub fn is_history_completed(
        &self,
        plugin_id: &str,
        item_id: &str,
        episode_key: Option<&str>,
    ) -> Result<bool, AppError> {
        let conn = self.lock()?;
        let ep_key = episode_key.unwrap_or("");
        let flag: Option<i64> = conn
            .query_row(
                "SELECT completed FROM watch_history
                 WHERE plugin_id = ?1 AND item_id = ?2 AND episode_key = ?3 AND deleted_at IS NULL",
                params![plugin_id, item_id, ep_key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(flag.unwrap_or(0) != 0)
    }

    pub fn set_external_cache(
        &self,
        cache_key: &str,
        payload_json: &str,
        updated_at: i64,
    ) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO external_id_cache (cache_key, payload_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(cache_key) DO UPDATE SET
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at",
            params![cache_key, payload_json, updated_at],
        )?;
        Ok(())
    }

    pub fn load_nuvio_plugin_health(
        &self,
    ) -> Result<HashMap<String, PersistedNuvioHealth>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT plugin_id, successes, consecutive_failures, attempts, last_status, updated_at
             FROM nuvio_plugin_health",
        )?;
        let rows = stmt.query_map([], |row| {
            let plugin_id: String = row.get(0)?;
            let successes: i64 = row.get(1)?;
            let consecutive_failures: i64 = row.get(2)?;
            let attempts: i64 = row.get(3)?;
            let last_status: Option<String> = row.get(4)?;
            let updated_at: i64 = row.get(5)?;
            Ok((
                plugin_id,
                PersistedNuvioHealth {
                    successes: successes.max(0) as u32,
                    consecutive_failures: consecutive_failures.max(0) as u32,
                    attempts: attempts.max(0) as u32,
                    last_status,
                    updated_at,
                },
            ))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (id, health) = r?;
            out.insert(id, health);
        }
        Ok(out)
    }

    pub fn upsert_nuvio_plugin_health(
        &self,
        plugin_id: &str,
        successes: u32,
        consecutive_failures: u32,
        attempts: u32,
        last_status: Option<&str>,
    ) -> Result<(), AppError> {
        let conn = self.lock()?;
        let now_ms = Utc::now().timestamp_millis();
        conn.execute(
            "INSERT INTO nuvio_plugin_health
                (plugin_id, successes, consecutive_failures, attempts, last_status, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(plugin_id) DO UPDATE SET
                successes = excluded.successes,
                consecutive_failures = excluded.consecutive_failures,
                attempts = excluded.attempts,
                last_status = excluded.last_status,
                updated_at = excluded.updated_at",
            params![
                plugin_id,
                successes as i64,
                consecutive_failures as i64,
                attempts as i64,
                last_status,
                now_ms
            ],
        )?;
        Ok(())
    }

    pub fn delete_nuvio_plugin_health(&self, plugin_id: &str) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM nuvio_plugin_health WHERE plugin_id = ?1",
            params![plugin_id],
        )?;
        Ok(())
    }

    pub fn clear_all_nuvio_plugin_health(&self) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM nuvio_plugin_health", [])?;
        Ok(())
    }

    /// Prune unreferenced `__search_cache__` items (keeping up to `keep_limit` newest rows,
    /// while never deleting items present in `favorites` or active `watch_history`).
    pub fn prune_search_cache(&self, keep_limit: usize) -> Result<usize, AppError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let deleted = tx.execute(
            "DELETE FROM media_items
             WHERE rowid IN (
                 SELECT m.rowid
                 FROM media_items m
                 WHERE COALESCE(m.section, '') = ?1
                   AND NOT EXISTS (
                       SELECT 1 FROM favorites f
                       WHERE f.plugin_id = m.plugin_id AND f.item_id = m.item_id
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM watch_history h
                       WHERE h.plugin_id = m.plugin_id
                         AND h.item_id = m.item_id
                         AND h.deleted_at IS NULL
                   )
                 ORDER BY m.rowid DESC
                 LIMIT -1 OFFSET ?2
             )",
            params![SEARCH_CACHE_SECTION, keep_limit as i64],
        )?;
        if deleted > 0 {
            rebuild_fts(&tx)?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Clear all unreferenced transient search/enrichment cache rows without touching
    /// favorites, watch history, playlists, or enabled repository catalogs.
    pub fn clear_transient_caches(&self) -> Result<usize, AppError> {
        let pruned_items = self.prune_search_cache(0)?;
        let conn = self.lock()?;
        let cleared_ext = conn.execute("DELETE FROM external_id_cache", [])?;
        Ok(pruned_items + cleared_ext)
    }

}

mod helpers;
mod sync_downloads;
pub use helpers::merge_unique_languages;
use helpers::*;

#[cfg(test)]
mod tests;
