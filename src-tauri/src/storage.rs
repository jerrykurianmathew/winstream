use crate::error::AppError;
use crate::models::{
    AppSettings, AppSettingsPatch, AspectRatio, CatalogItem, CatalogPage, EpisodeDetail,
    ExternalIds, LibrarySnapshot, MediaCategory, MediaDetail, PluginRepository, QualityBadge,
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

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    db_path: String,
    portable_mode: bool,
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
        let mut stmt = conn.prepare(
            "SELECT episode_key, position_secs, duration_secs, completed
             FROM watch_history
             WHERE plugin_id = ?1 AND item_id = ?2 AND episode_key != ''",
        )?;
        let rows = stmt.query_map(params![plugin_id, item_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, f64>(1)?, r.get::<_, f64>(2)?, r.get::<_, i64>(3)? != 0),
            ))
        })?;
        let mut map = HashMap::new();
        for r in rows {
            let (k, v) = r?;
            map.insert(k, v);
        }
        Ok(map)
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

            tx.execute(
                "INSERT INTO media_items (
                    plugin_id, item_id, title, category, description, poster_url, aspect_ratio,
                    quality, stream_type, stream_url, year, duration_label,
                    simkl_id, imdb_id, tmdb_id, mal_id,
                    section, backdrop_url, rating, genres_json, audio_languages_json, sort_order, stremio_type
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)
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
                    stremio_type = COALESCE(excluded.stremio_type, media_items.stremio_type)",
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

        let should_prune = prune_missing && (!repo.items.is_empty() || existing_map.is_empty());
        if should_prune {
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
                   AND (?1 IS NULL OR m.category = ?1)
                   AND (?2 = 0 OR m.category = 'anime' OR lower(coalesce(m.genres_json, '')) LIKE '%anime%' OR lower(coalesce(m.section, '')) LIKE '%anime%' OR m.mal_id IS NOT NULL)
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
                   AND (?3 = 0 OR m.category = 'anime' OR lower(coalesce(m.genres_json, '')) LIKE '%anime%' OR lower(coalesce(m.section, '')) LIKE '%anime%' OR m.mal_id IS NOT NULL)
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
                   AND (?1 IS NULL OR m.category = ?1)
                   AND (?2 = 0 OR m.category = 'anime' OR lower(coalesce(m.genres_json, '')) LIKE '%anime%' OR lower(coalesce(m.section, '')) LIKE '%anime%' OR m.mal_id IS NOT NULL)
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

        // Attach latest watch progress for each item
        for item in &mut items {
            if let Some((pos, dur, comp, ep_key)) = query_latest_progress(&conn, &item.plugin_id, &item.item_id)? {
                item.progress_secs = Some(pos);
                item.duration_secs = Some(dur);
                item.completed = comp;
                item.episode_key = if ep_key.is_empty() { None } else { Some(ep_key) };
            }
        }

        let total = items.len();
        Ok(CatalogPage { items, total })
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

        let sources = query_sources(&conn, plugin_id, item_id, None, None)?;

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
            let ep_sources = query_sources(
                &conn,
                plugin_id,
                item_id,
                Some(season_num as i64),
                Some(ep_num as i64),
            )?;
            let (pos, dur, comp) = query_episode_progress(&conn, plugin_id, item_id, &episode_key)?;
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

        let mut simkl_items = Vec::new();
        for row in rows {
            let mut entry = row?;
            entry.matched_item = find_matching_catalog_item(&catalog, &entry);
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

    pub fn list_downloads(&self) -> Result<Vec<crate::downloads::DownloadItem>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, plugin_id, plugin_name, item_id, episode_key, title, episode_title,
                    category, poster_url, source_url, file_path, total_bytes, downloaded_bytes,
                    status, error_msg, headers_json, created_at
             FROM downloads
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(crate::downloads::DownloadItem {
                id: row.get(0)?,
                plugin_id: row.get(1)?,
                plugin_name: row.get(2)?,
                item_id: row.get(3)?,
                episode_key: row.get(4)?,
                title: row.get(5)?,
                episode_title: row.get(6)?,
                category: row.get(7)?,
                poster_url: row.get(8)?,
                source_url: row.get(9)?,
                file_path: row.get(10)?,
                total_bytes: row.get::<_, i64>(11)?.max(0) as u64,
                downloaded_bytes: row.get::<_, i64>(12)?.max(0) as u64,
                status: row.get(13)?,
                error_msg: row.get(14)?,
                headers_json: row.get(15)?,
                created_at: row.get(16)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_download(
        &self,
        id: &str,
    ) -> Result<Option<crate::downloads::DownloadItem>, AppError> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT id, plugin_id, plugin_name, item_id, episode_key, title, episode_title,
                    category, poster_url, source_url, file_path, total_bytes, downloaded_bytes,
                    status, error_msg, headers_json, created_at
             FROM downloads
             WHERE id = ?1",
            params![id],
            |row| {
                Ok(crate::downloads::DownloadItem {
                    id: row.get(0)?,
                    plugin_id: row.get(1)?,
                    plugin_name: row.get(2)?,
                    item_id: row.get(3)?,
                    episode_key: row.get(4)?,
                    title: row.get(5)?,
                    episode_title: row.get(6)?,
                    category: row.get(7)?,
                    poster_url: row.get(8)?,
                    source_url: row.get(9)?,
                    file_path: row.get(10)?,
                    total_bytes: row.get::<_, i64>(11)?.max(0) as u64,
                    downloaded_bytes: row.get::<_, i64>(12)?.max(0) as u64,
                    status: row.get(13)?,
                    error_msg: row.get(14)?,
                    headers_json: row.get(15)?,
                    created_at: row.get(16)?,
                })
            },
        )
        .optional()
        .map_err(AppError::from)
    }

    pub fn upsert_download(&self, item: &crate::downloads::DownloadItem) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO downloads (
                id, plugin_id, plugin_name, item_id, episode_key, title, episode_title,
                category, poster_url, source_url, file_path, total_bytes, downloaded_bytes,
                status, error_msg, headers_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(id) DO UPDATE SET
                total_bytes = excluded.total_bytes,
                downloaded_bytes = excluded.downloaded_bytes,
                status = excluded.status,
                error_msg = excluded.error_msg",
            params![
                item.id,
                item.plugin_id,
                item.plugin_name,
                item.item_id,
                item.episode_key,
                item.title,
                item.episode_title,
                item.category,
                item.poster_url,
                item.source_url,
                item.file_path,
                item.total_bytes as i64,
                item.downloaded_bytes as i64,
                item.status,
                item.error_msg,
                item.headers_json,
                item.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn delete_download(&self, id: &str) -> Result<(), AppError> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM downloads WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn export_repos_backup(&self) -> Result<String, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, source_type, source_url, enabled, raw_json FROM repositories ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let raw_str: String = row.get(4)?;
            let manifest: serde_json::Value =
                serde_json::from_str(&raw_str).unwrap_or(serde_json::Value::Null);
            Ok(serde_json::json!({
                "id": row.get::<_, String>(0)?,
                "sourceType": row.get::<_, String>(1)?,
                "sourceUrl": row.get::<_, Option<String>>(2)?,
                "enabled": row.get::<_, i64>(3)? != 0,
                "manifest": manifest,
            }))
        })?;
        let mut entries = Vec::new();
        for r in rows {
            entries.push(r?);
        }
        serde_json::to_string_pretty(&serde_json::json!({
            "exportedAt": Utc::now().to_rfc3339(),
            "repositories": entries
        }))
        .map_err(AppError::from)
    }

    pub fn get_diagnostics(&self) -> Result<StorageDiagnostics, AppError> {
        let conn = self.lock()?;
        let repo_count: i64 = conn.query_row("SELECT COUNT(*) FROM repositories", [], |r| r.get(0))?;
        let catalog_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM media_items m JOIN repositories r ON r.id = m.plugin_id WHERE r.enabled = 1",
            [],
            |r| r.get(0),
        )?;
        let history_count: i64 = conn.query_row("SELECT COUNT(*) FROM watch_history", [], |r| r.get(0))?;
        Ok(StorageDiagnostics {
            db_path: self.db_path.clone(),
            portable_mode: self.portable_mode,
            repo_count: repo_count as usize,
            catalog_count: catalog_count as usize,
            history_count: history_count as usize,
        })
    }

    pub fn list_synced_playlists(&self) -> Result<Vec<crate::sync::SyncPlaylistItem>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, profile_id, playlist_name, provider_id, media_id, title, poster_url, media_type, updated_at, deleted_at
             FROM synced_playlists
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(crate::sync::SyncPlaylistItem {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                playlist_name: row.get(2)?,
                provider_id: row.get(3)?,
                media_id: row.get(4)?,
                title: row.get(5)?,
                poster_url: row.get(6)?,
                media_type: row.get(7)?,
                updated_at: row.get(8)?,
                deleted_at: row.get(9)?,
            })
        })?;
        let mut items = Vec::new();
        for r in rows {
            items.push(r?);
        }
        Ok(items)
    }

    pub fn upsert_synced_playlists(
        &self,
        items: &[crate::sync::SyncPlaylistItem],
    ) -> Result<(), AppError> {
        if items.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO synced_playlists (
                    id, profile_id, playlist_name, provider_id, media_id, title, poster_url, media_type, updated_at, deleted_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                    profile_id = excluded.profile_id,
                    playlist_name = excluded.playlist_name,
                    provider_id = excluded.provider_id,
                    media_id = excluded.media_id,
                    title = excluded.title,
                    poster_url = excluded.poster_url,
                    media_type = excluded.media_type,
                    updated_at = excluded.updated_at,
                    deleted_at = excluded.deleted_at
                 WHERE excluded.updated_at >= synced_playlists.updated_at",
            )?;
            for item in items {
                stmt.execute(params![
                    item.id,
                    item.profile_id,
                    item.playlist_name,
                    item.provider_id,
                    item.media_id,
                    item.title,
                    item.poster_url,
                    item.media_type,
                    item.updated_at,
                    item.deleted_at,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_sync_profiles(&self) -> Result<Vec<crate::sync::SyncProfile>, AppError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, avatar_color, updated_at, deleted_at
             FROM sync_profiles_cache
             ORDER BY updated_at ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(crate::sync::SyncProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                avatar_color: row.get(2)?,
                updated_at: row.get(3)?,
                deleted_at: row.get(4)?,
            })
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn replace_sync_profiles(
        &self,
        profiles: &[crate::sync::SyncProfile],
    ) -> Result<(), AppError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM sync_profiles_cache", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO sync_profiles_cache (id, name, avatar_color, updated_at, deleted_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for p in profiles {
                stmt.execute(params![
                    p.id,
                    p.name,
                    p.avatar_color,
                    p.updated_at,
                    p.deleted_at,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

fn resolve_db_path(app_data_dir: &Path) -> (PathBuf, bool) {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let data_dir = dir.join("data");
            if dir.join("portable.flag").exists() || data_dir.is_dir() {
                return (data_dir.join("winstream.db"), true);
            }
        }
    }
    (app_data_dir.join("winstream.db"), false)
}

fn resolve_primary_stream(item: &crate::models::MediaItem) -> (StreamType, Option<String>, QualityBadge) {
    if let (Some(url), Some(st)) = (&item.stream_url, item.stream_type) {
        return (st, Some(url.clone()), item.quality.clone());
    }
    if let Some(src) = item.sources.as_ref().and_then(|s| s.first()) {
        return (src.stream_type, Some(src.url.clone()), src.quality.clone());
    }
    if let Some(ep) = item
        .seasons
        .as_ref()
        .and_then(|s| s.first())
        .and_then(|s| s.episodes.first())
    {
        if let (Some(url), Some(st)) = (&ep.stream_url, ep.stream_type) {
            return (st, Some(url.clone()), ep.quality.clone().unwrap_or_else(|| item.quality.clone()));
        }
        if let Some(src) = ep.sources.as_ref().and_then(|s| s.first()) {
            return (src.stream_type, Some(src.url.clone()), src.quality.clone());
        }
    }
    (StreamType::Hls, None, item.quality.clone())
}

fn insert_stream_source(
    tx: &rusqlite::Transaction<'_>,
    plugin_id: &str,
    item_id: &str,
    season_num: Option<i64>,
    episode_num: Option<i64>,
    src: &StreamSource,
) -> Result<(), AppError> {
    let headers_json = src
        .headers
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let subs_json = src
        .subtitles
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;

    tx.execute(
        "INSERT INTO stream_sources (
            plugin_id, item_id, season_num, episode_num, label, url, stream_type, quality, headers_json, subtitles_json
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            plugin_id,
            item_id,
            season_num,
            episode_num,
            src.label,
            src.url,
            src.stream_type.as_str(),
            src.quality.as_str(),
            headers_json,
            subs_json
        ],
    )?;
    Ok(())
}

fn rebuild_fts(tx: &rusqlite::Transaction<'_>) -> Result<(), AppError> {
    tx.execute("DELETE FROM media_items_fts", [])?;
    tx.execute(
        "INSERT INTO media_items_fts (plugin_id, item_id, title, description, quality, plugin_name)
         SELECT m.plugin_id, m.item_id, m.title, COALESCE(m.description, ''), m.quality, r.name
         FROM media_items m
         JOIN repositories r ON r.id = m.plugin_id
         WHERE r.enabled = 1",
        [],
    )?;
    Ok(())
}

fn build_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|tok| tok.len() >= 2)
        .map(|tok| format!("\"{}\"*", tok.replace('"', "")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" AND "))
    }
}

fn ensure_media_items_columns(conn: &Connection) -> Result<(), AppError> {
    let mut existing = std::collections::HashSet::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_info(media_items)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for r in rows {
            existing.insert(r?);
        }
    }
    let additions = [
        ("section", "TEXT"),
        ("backdrop_url", "TEXT"),
        ("rating", "TEXT"),
        ("genres_json", "TEXT"),
        ("audio_languages_json", "TEXT"),
        ("stremio_type", "TEXT"),
        ("sort_order", "INTEGER NOT NULL DEFAULT 0"),
    ];
    for (col, ddl) in additions {
        if !existing.contains(col) {
            conn.execute(
                &format!("ALTER TABLE media_items ADD COLUMN {col} {ddl}"),
                [],
            )?;
        }
    }
    Ok(())
}

fn ensure_watch_history_columns(conn: &Connection) -> Result<(), AppError> {
    let mut existing = std::collections::HashSet::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_info(watch_history)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for r in rows {
            existing.insert(r?);
        }
    }
    let additions = [
        ("season_number", "INTEGER"),
        ("episode_number", "INTEGER"),
        ("updated_at", "INTEGER NOT NULL DEFAULT 0"),
        ("deleted_at", "INTEGER"),
        ("progress_dirty", "INTEGER NOT NULL DEFAULT 1"),
    ];
    let added_updated_at = !existing.contains("updated_at");
    for (col, ddl) in additions {
        if !existing.contains(col) {
            conn.execute(
                &format!("ALTER TABLE watch_history ADD COLUMN {col} {ddl}"),
                [],
            )?;
        }
    }
    if added_updated_at {
        let _ = conn.execute(
            "UPDATE watch_history
             SET updated_at = COALESCE(CAST(strftime('%s', played_at) AS INTEGER) * 1000, 0)
             WHERE updated_at = 0",
            [],
        );
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_watch_history_dirty
            ON watch_history(progress_dirty, updated_at);",
    )?;
    Ok(())
}

fn parse_season_episode(episode_key: &str) -> (Option<i64>, Option<i64>) {
    let trimmed = episode_key.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('s') {
        if let Some(pos) = rest.find('e') {
            let s_part = rest[..pos].trim_end_matches('_');
            let e_part: String = rest[pos + 1..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let (Ok(s), Ok(e)) = (s_part.parse::<i64>(), e_part.parse::<i64>()) {
                if (0..500).contains(&s) && (0..10_000).contains(&e) {
                    return (Some(s), Some(e));
                }
            }
        }
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    if parts.len() >= 2 {
        let s_str = parts[parts.len() - 2];
        let e_str = parts[parts.len() - 1];
        if let (Ok(s), Ok(e)) = (s_str.parse::<i64>(), e_str.parse::<i64>()) {
            if (0..500).contains(&s) && (0..10_000).contains(&e) {
                return (Some(s), Some(e));
            }
        }
    }
    (None, None)
}

pub fn merge_unique_languages(existing: &[String], incoming: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in existing.iter().chain(incoming.iter()) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.iter().any(|e| e.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.chars().take(40).collect());
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}

fn map_catalog_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CatalogItem> {
    let cat_s: String = row.get(4)?;
    let ar_s: String = row.get(7)?;
    let q_s: String = row.get(8)?;
    let st_s: String = row.get(9)?;
    let genres_json: Option<String> = row.get(21)?;
    let genres = genres_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default();
    let audio_languages_json: Option<String> = row.get(22)?;
    let audio_languages = audio_languages_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default();
    Ok(CatalogItem {
        plugin_id: row.get(0)?,
        plugin_name: row.get(1)?,
        item_id: row.get(2)?,
        title: row.get(3)?,
        category: MediaCategory::from_db(&cat_s),
        description: row.get(5)?,
        poster_url: row.get(6)?,
        aspect_ratio: AspectRatio::from_db(&ar_s),
        quality: QualityBadge::from_db(&q_s),
        stream_type: StreamType::from_db(&st_s),
        stream_url: row.get(10)?,
        year: row.get(11)?,
        duration_label: row.get(12)?,
        external_ids: ExternalIds {
            simkl_id: row.get::<_, Option<i64>>(13)?.map(|v| v as u64),
            imdb_id: row.get(14)?,
            tmdb_id: row.get::<_, Option<i64>>(15)?.map(|v| v as u64),
            mal_id: row.get::<_, Option<i64>>(16)?.map(|v| v as u64),
        },
        is_favorite: row.get::<_, i64>(17)? != 0,
        progress_secs: None,
        duration_secs: None,
        completed: false,
        episode_key: None,
        section: row.get(18)?,
        backdrop_url: row.get(19)?,
        rating: row.get(20)?,
        genres,
        audio_languages,
        stremio_type: row.get(23)?,
    })
}

fn query_latest_progress(
    conn: &Connection,
    plugin_id: &str,
    item_id: &str,
) -> Result<Option<(f64, f64, bool, String)>, AppError> {
    conn.query_row(
        "SELECT position_secs, duration_secs, completed, episode_key
         FROM watch_history
         WHERE plugin_id = ?1 AND item_id = ?2
         ORDER BY played_at DESC
         LIMIT 1",
        params![plugin_id, item_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0, row.get(3)?)),
    )
    .optional()
    .map_err(AppError::from)
}

fn query_episode_progress(
    conn: &Connection,
    plugin_id: &str,
    item_id: &str,
    episode_key: &str,
) -> Result<(f64, f64, bool), AppError> {
    let row = conn
        .query_row(
            "SELECT position_secs, duration_secs, completed
             FROM watch_history
             WHERE plugin_id = ?1 AND item_id = ?2 AND episode_key = ?3",
            params![plugin_id, item_id, episode_key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)),
        )
        .optional()?;
    Ok(row.unwrap_or((0.0, 0.0, false)))
}

fn query_sources(
    conn: &Connection,
    plugin_id: &str,
    item_id: &str,
    season_num: Option<i64>,
    episode_num: Option<i64>,
) -> Result<Vec<StreamSource>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT label, url, stream_type, quality, headers_json, subtitles_json
         FROM stream_sources
         WHERE plugin_id = ?1 AND item_id = ?2
           AND ((?3 IS NULL AND season_num IS NULL) OR season_num = ?3)
           AND ((?4 IS NULL AND episode_num IS NULL) OR episode_num = ?4)
         ORDER BY id ASC",
    )?;
    let rows = stmt.query_map(params![plugin_id, item_id, season_num, episode_num], |row| {
        let st: String = row.get(2)?;
        let q: String = row.get(3)?;
        let h_json: Option<String> = row.get(4)?;
        let s_json: Option<String> = row.get(5)?;
        let headers: Option<HashMap<String, String>> =
            h_json.and_then(|s| serde_json::from_str(&s).ok());
        let subtitles: Option<Vec<SubtitleTrack>> =
            s_json.and_then(|s| serde_json::from_str(&s).ok());
        Ok(StreamSource {
            label: row.get(0)?,
            url: row.get(1)?,
            stream_type: StreamType::from_db(&st),
            quality: QualityBadge::from_db(&q),
            headers,
            subtitles,
        })
    })?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn normalize_title(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn find_matching_catalog_item(catalog: &[CatalogItem], simkl: &SimklListItem) -> Option<CatalogItem> {
    if let Some(found) = catalog.iter().find(|c| c.external_ids.simkl_id == Some(simkl.simkl_id)) {
        return Some(found.clone());
    }
    if let Some(imdb) = &simkl.imdb_id {
        if let Some(found) = catalog
            .iter()
            .find(|c| c.external_ids.imdb_id.as_deref() == Some(imdb.as_str()))
        {
            return Some(found.clone());
        }
    }
    if let Some(tmdb) = simkl.tmdb_id {
        if let Some(found) = catalog.iter().find(|c| c.external_ids.tmdb_id == Some(tmdb)) {
            return Some(found.clone());
        }
    }
    if let Some(mal) = simkl.mal_id {
        if let Some(found) = catalog.iter().find(|c| c.external_ids.mal_id == Some(mal)) {
            return Some(found.clone());
        }
    }

    let target = normalize_title(&simkl.title);
    catalog
        .iter()
        .find(|c| {
            normalize_title(&c.title) == target
                && match (c.year, simkl.year) {
                    (Some(a), Some(b)) => (a - b).abs() <= 1,
                    _ => true,
                }
        })
        .cloned()
}

fn lookup_simkl_status(
    conn: &Connection,
    ids: &ExternalIds,
    title: &str,
    year: Option<i32>,
) -> Result<Option<SimklStatus>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT simkl_id, status, title, year, imdb_id, tmdb_id, mal_id FROM simkl_list_items",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)? as u64,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<i32>>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<i64>>(5)?.map(|v| v as u64),
            row.get::<_, Option<i64>>(6)?.map(|v| v as u64),
        ))
    })?;

    let target_title = normalize_title(title);
    let mut fallback: Option<SimklStatus> = None;

    for r in rows {
        let (sid, st_s, s_title, s_year, s_imdb, s_tmdb, s_mal) = r?;
        let st = match SimklStatus::from_str(&st_s) {
            Some(s) => s,
            None => continue,
        };
        if ids.simkl_id == Some(sid)
            || (ids.imdb_id.is_some() && ids.imdb_id == s_imdb)
            || (ids.tmdb_id.is_some() && ids.tmdb_id == s_tmdb)
            || (ids.mal_id.is_some() && ids.mal_id == s_mal)
        {
            return Ok(Some(st));
        }
        if fallback.is_none()
            && normalize_title(&s_title) == target_title
            && match (year, s_year) {
                (Some(a), Some(b)) => (a - b).abs() <= 1,
                _ => true,
            }
        {
            fallback = Some(st);
        }
    }
    Ok(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts5_search_and_history_persistence() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let test_repo_json = r#"{
          "repoVersion": 1,
          "id": "test-hls-repo",
          "name": "Test HLS Repo",
          "description": "Local unit test repository",
          "items": [
            {
              "id": "bbb-mux-hls",
              "title": "Big Buck Bunny",
              "category": "movies",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls",
              "quality": "1080p",
              "aspectRatio": "16:9"
            }
          ]
        }"#;
        let parsed: PluginRepository = serde_json::from_str(test_repo_json).expect("parse repo");
        db.add_parsed_repository(&parsed, "inline", None, test_repo_json)
            .expect("add test repo");

        let repos = db.list_repositories().expect("list repos");
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].id, "test-hls-repo");
        assert_eq!(repos[0].item_count, 1);

        let search_res = db.query_catalog("Bunny", "all", 50, 0).expect("fts5 search");
        assert_eq!(search_res.items.len(), 1);
        assert_eq!(search_res.items[0].title, "Big Buck Bunny");

        let entry = db
            .record_history_launch(
                "test-hls-repo",
                "bbb-mux-hls",
                None,
                "Big Buck Bunny",
                None,
                "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                StreamType::Hls,
                &QualityBadge::Fhd1080p,
                MediaCategory::Movies,
                None,
                0.0,
            )
            .expect("record launch");
        assert_eq!(entry.title, "Big Buck Bunny");

        db.update_watch_progress("test-hls-repo", "bbb-mux-hls", None, 120.0, 600.0, false)
            .expect("update progress");

        let hist = db.list_history(20).expect("list history");
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].position_secs, 120.0);
        assert!(!hist[0].completed);

        // Removing repo drops catalog cleanly
        db.remove_repo("test-hls-repo").expect("remove repo");
        let after = db.query_catalog("", "all", 50, 0).expect("empty catalog");
        assert!(after.items.is_empty());
    }

    #[test]
    fn validates_series_episodes_and_favorite_toggle() {
        let db = Database::open_in_memory().expect("open db");
        let series_json = r#"{
          "repoVersion": 1,
          "id": "series-test-repo",
          "name": "Series Test",
          "items": [
            {
              "id": "open-series",
              "title": "Open Test Anthology",
              "category": "series",
              "quality": "1080p",
              "aspectRatio": "16:9",
              "externalIds": { "tmdbId": 10378 },
              "seasons": [
                {
                  "seasonNumber": 1,
                  "episodes": [
                    {
                      "episodeNumber": 1,
                      "title": "Episode One",
                      "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                      "streamType": "hls",
                      "quality": "1080p"
                    }
                  ]
                }
              ]
            }
          ]
        }"#;

        let parsed: PluginRepository =
            serde_json::from_str(series_json).expect("valid series json");
        db.add_parsed_repository(&parsed, "local", None, series_json)
            .expect("add series repo");
        let detail = db
            .get_media_detail("series-test-repo", "open-series")
            .expect("detail");
        assert_eq!(detail.seasons.len(), 1);
        assert_eq!(detail.seasons[0].episodes[0].episode_key, "S01E01");

        let fav = db
            .toggle_favorite("series-test-repo", "open-series")
            .expect("fav on");
        assert!(fav);
        let lib = db.get_library_snapshot().expect("library snapshot");
        assert_eq!(lib.favorites.len(), 1);
    }

    #[test]
    fn preserves_section_metadata_and_sort_order() {
        let db = Database::open_in_memory().expect("open db");
        let curated_json = r#"{
          "repoVersion": 1,
          "id": "curated-sections-repo",
          "name": "Curated Repo",
          "items": [
            {
              "id": "z-first-curated",
              "title": "Zebra Opening Feature",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls",
              "section": "Trending Movies",
              "backdropUrl": "https://example.com/backdrop-z.jpg",
              "rating": "8.6",
              "genres": ["Action", "Thriller"]
            },
            {
              "id": "a-second-curated",
              "title": "Alpha Second Row Item",
              "category": "movies",
              "quality": "4K",
              "aspectRatio": "2:3",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls",
              "section": "Bollywood",
              "rating": "7.9",
              "genres": ["Drama"]
            }
          ]
        }"#;

        let parsed: PluginRepository =
            serde_json::from_str(curated_json).expect("valid curated json");
        db.add_parsed_repository(&parsed, "remote", None, curated_json)
            .expect("add curated repo");

        let catalog = db.query_catalog("", "all", 50, 0).expect("query catalog");
        let curated_items: Vec<&CatalogItem> = catalog
            .items
            .iter()
            .filter(|c| c.plugin_id == "curated-sections-repo")
            .collect();
        assert_eq!(curated_items.len(), 2);
        // Curated row/insertion order preserved over alphabetical order ("Zebra" stays before "Alpha")
        assert_eq!(curated_items[0].item_id, "z-first-curated");
        assert_eq!(curated_items[0].section.as_deref(), Some("Trending Movies"));
        assert_eq!(
            curated_items[0].backdrop_url.as_deref(),
            Some("https://example.com/backdrop-z.jpg")
        );
        assert_eq!(curated_items[0].rating.as_deref(), Some("8.6"));
        assert_eq!(curated_items[0].genres, vec!["Action", "Thriller"]);
        assert_eq!(curated_items[1].item_id, "a-second-curated");
        assert_eq!(curated_items[1].section.as_deref(), Some("Bollywood"));

        // Non-demo repo comes before demo repo in catalog ordering
        assert_eq!(catalog.items[0].plugin_id, "curated-sections-repo");
    }

    #[test]
    fn filters_anime_by_category_or_genre_metadata() {
        let db = Database::open_in_memory().expect("open db");
        let anime_json = r#"{
          "repoVersion": 1,
          "id": "anime-filter-repo",
          "name": "Anime Test",
          "items": [
            {
              "id": "direct-anime",
              "title": "Frieren Journey",
              "category": "anime",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            },
            {
              "id": "series-tagged-anime",
              "title": "Blue Box",
              "category": "series",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Anime", "Romance"],
              "seasons": [
                {
                  "seasonNumber": 1,
                  "episodes": [
                    {
                      "episodeNumber": 1,
                      "title": "Ep 1",
                      "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                      "streamType": "hls"
                    }
                  ]
                }
              ]
            },
            {
              "id": "plain-drama-movie",
              "title": "Midnight Drama",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Drama"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;

        let parsed: PluginRepository = serde_json::from_str(anime_json).expect("valid anime json");
        db.add_parsed_repository(&parsed, "local", None, anime_json)
            .expect("add anime repo");

        let anime_page = db.query_catalog("", "anime", 50, 0).expect("query anime");
        let ids: Vec<&str> = anime_page.items.iter().map(|i| i.item_id.as_str()).collect();
        assert!(ids.contains(&"direct-anime"));
        assert!(ids.contains(&"series-tagged-anime"));
        assert!(!ids.contains(&"plain-drama-movie"));
    }

    #[test]
    fn persists_and_merges_audio_languages_across_repo_refresh() {
        let db = Database::open_in_memory().expect("open db");
        let repo_json = r#"{
          "repoVersion": 1,
          "id": "audio-test-repo",
          "name": "Audio Repo",
          "items": [
            {
              "id": "k-show-1",
              "title": "Tantara",
              "category": "series",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "audioLanguages": ["Korean"],
              "seasons": [
                {
                  "seasonNumber": 1,
                  "episodes": [
                    {
                      "episodeNumber": 1,
                      "title": "Ep 1",
                      "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                      "streamType": "hls"
                    }
                  ]
                }
              ]
            }
          ]
        }"#;

        let parsed: PluginRepository = serde_json::from_str(repo_json).expect("valid repo json");
        db.add_parsed_repository(&parsed, "local", None, repo_json)
            .expect("add audio repo");

        let merged = db
            .update_media_audio_languages(
                "audio-test-repo",
                "k-show-1",
                &["korean".to_string(), "Hindi".to_string()],
            )
            .expect("merge audio languages");
        assert_eq!(merged, vec!["Korean", "Hindi"]);

        // Simulate repository refresh where manifest only includes Korean
        db.refresh_parsed_repository_with_options(
            "audio-test-repo",
            &parsed,
            "local",
            None,
            repo_json,
            true,
        )
        .expect("refresh repo preserves learned languages");

        let detail = db
            .get_media_detail("audio-test-repo", "k-show-1")
            .expect("load refreshed detail");
        assert_eq!(detail.item.audio_languages, vec!["Korean", "Hindi"]);
    }

    #[test]
    fn partial_refresh_merges_items_genres_languages_and_preserves_favorites() {
        let db = Database::open_in_memory().expect("open db");
        let initial_json = r#"{
          "repoVersion": 1,
          "id": "partial-sync-repo",
          "name": "Partial Sync Repo",
          "items": [
            {
              "id": "item-1",
              "title": "First Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Drama"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            },
            {
              "id": "item-2",
              "title": "Second Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Action"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let initial_repo: PluginRepository = serde_json::from_str(initial_json).unwrap();
        db.add_parsed_repository(&initial_repo, "stremio", None, initial_json)
            .unwrap();
        assert!(db.toggle_favorite("partial-sync-repo", "item-1").unwrap());
        db.update_media_enrichment(
            "partial-sync-repo",
            "item-1",
            &["Hindi".to_string()],
            Some("tt1234567"),
        )
        .unwrap();

        // Simulate partial refresh where only item-1 returned with a newly seen genre
        let partial_json = r#"{
          "repoVersion": 1,
          "id": "partial-sync-repo",
          "name": "Partial Sync Repo",
          "items": [
            {
              "id": "item-1",
              "title": "First Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Thriller"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let partial_repo: PluginRepository = serde_json::from_str(partial_json).unwrap();
        db.refresh_parsed_repository_with_options(
            "partial-sync-repo",
            &partial_repo,
            "stremio",
            None,
            partial_json,
            false,
        )
        .unwrap();

        let item1 = db.get_media_detail("partial-sync-repo", "item-1").unwrap().item;
        assert!(item1.is_favorite);
        assert_eq!(item1.external_ids.imdb_id.as_deref(), Some("tt1234567"));
        assert_eq!(item1.audio_languages, vec!["Hindi"]);
        assert_eq!(item1.genres, vec!["Drama", "Thriller"]);

        // Second item missed in partial fetch is still retained
        let item2 = db.get_media_detail("partial-sync-repo", "item-2").unwrap().item;
        assert_eq!(item2.title, "Second Title");
    }

    #[test]
    fn full_refresh_preserves_favorites_and_learned_enrichment() {
        let db = Database::open_in_memory().expect("open db");
        let initial_json = r#"{
          "repoVersion": 1,
          "id": "full-sync-repo",
          "name": "Full Sync Repo",
          "items": [
            {
              "id": "keep-item",
              "title": "Keep Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Drama"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            },
            {
              "id": "remove-item",
              "title": "Removed Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let initial_repo: PluginRepository = serde_json::from_str(initial_json).unwrap();
        db.add_parsed_repository(&initial_repo, "stremio", None, initial_json)
            .unwrap();
        assert!(db.toggle_favorite("full-sync-repo", "keep-item").unwrap());
        db.update_media_enrichment(
            "full-sync-repo",
            "keep-item",
            &["English".to_string()],
            Some("tt7654321"),
        )
        .unwrap();

        let next_json = r#"{
          "repoVersion": 1,
          "id": "full-sync-repo",
          "name": "Full Sync Repo",
          "items": [
            {
              "id": "keep-item",
              "title": "Keep Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Drama", "Action"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let next_repo: PluginRepository = serde_json::from_str(next_json).unwrap();
        db.refresh_parsed_repository_with_options(
            "full-sync-repo",
            &next_repo,
            "stremio",
            None,
            next_json,
            true,
        )
        .unwrap();

        let kept = db.get_media_detail("full-sync-repo", "keep-item").unwrap().item;
        assert!(kept.is_favorite);
        assert_eq!(kept.external_ids.imdb_id.as_deref(), Some("tt7654321"));
        assert_eq!(kept.audio_languages, vec!["English"]);
        assert_eq!(kept.genres, vec!["Drama", "Action"]);

        assert!(db.get_media_detail("full-sync-repo", "remove-item").is_err());
    }

    #[test]
    fn persists_and_updates_stremio_type_across_queries_and_refreshes() {
        let db = Database::open_in_memory().expect("open db");
        let initial_json = r#"{
          "repoVersion": 1,
          "id": "stremio-other-repo",
          "name": "Bridge Repo",
          "items": [
            {
              "id": "gotaku:one-piece",
              "title": "ONE PIECE",
              "category": "movies",
              "quality": "HLS",
              "aspectRatio": "2:3",
              "stremioType": "other"
            },
            {
              "id": "gotaku:legacy",
              "title": "Legacy Item",
              "category": "movies",
              "quality": "HLS",
              "aspectRatio": "2:3"
            }
          ]
        }"#;
        let initial_repo: PluginRepository = serde_json::from_str(initial_json).unwrap();
        db.add_parsed_repository(&initial_repo, "stremio", None, initial_json)
            .unwrap();

        let catalog = db.query_catalog("", "all", 50, 0).unwrap();
        let op = catalog
            .items
            .iter()
            .find(|i| i.item_id == "gotaku:one-piece")
            .unwrap();
        assert_eq!(op.stremio_type.as_deref(), Some("other"));

        db.update_media_stremio_type("stremio-other-repo", "gotaku:legacy", "other")
            .unwrap();
        let updated = db
            .get_media_detail("stremio-other-repo", "gotaku:legacy")
            .unwrap()
            .item;
        assert_eq!(updated.stremio_type.as_deref(), Some("other"));

        // Refresh without stremioType in JSON preserves previously learned stremio_type
        let next_json = r#"{
          "repoVersion": 1,
          "id": "stremio-other-repo",
          "name": "Bridge Repo",
          "items": [
            {
              "id": "gotaku:legacy",
              "title": "Legacy Item",
              "category": "movies",
              "quality": "HLS",
              "aspectRatio": "2:3"
            }
          ]
        }"#;
        let next_repo: PluginRepository = serde_json::from_str(next_json).unwrap();
        db.refresh_parsed_repository_with_options(
            "stremio-other-repo",
            &next_repo,
            "stremio",
            None,
            next_json,
            true,
        )
        .unwrap();
        let preserved = db
            .get_media_detail("stremio-other-repo", "gotaku:legacy")
            .unwrap()
            .item;
        assert_eq!(preserved.stremio_type.as_deref(), Some("other"));
    }

    #[test]
    fn tracks_episode_progress_marks_complete_at_85_pct_and_preserves_on_rewatch() {
        let db = Database::open_in_memory().expect("open db");
        let ep_key = Some("S01E05");

        // Launch episode 5 cleanly from start
        let launched = db
            .record_history_launch(
                "winstream-demo",
                "sintel",
                ep_key,
                "Sintel",
                Some("Episode 5"),
                "https://bitdash-a.akamaihd.net/content/sintel/hls/playlist.m3u8",
                StreamType::Hls,
                &QualityBadge::Fhd1080p,
                MediaCategory::Series,
                None,
                0.0,
            )
            .expect("record ep 5 launch");
        assert!(!launched.completed);

        // Partial watch (50% of 1000s -> not completed)
        db.update_watch_progress("winstream-demo", "sintel", ep_key, 500.0, 1000.0, false)
            .expect("update partial ep 5");
        let map_partial = db
            .get_episode_progress_map("winstream-demo", "sintel")
            .expect("episode map");
        assert_eq!(map_partial.get("S01E05"), Some(&(500.0, 1000.0, false)));

        // > 85% watched -> marked completed
        db.update_watch_progress("winstream-demo", "sintel", ep_key, 860.0, 1000.0, true)
            .expect("mark completed >= 85%");
        let map_complete = db
            .get_episode_progress_map("winstream-demo", "sintel")
            .expect("episode map completed");
        assert_eq!(map_complete.get("S01E05"), Some(&(860.0, 1000.0, true)));

        // Rewatching from beginning resets resume position to 0.0 while keeping completed status
        let rewatch = db
            .record_history_launch(
                "winstream-demo",
                "sintel",
                ep_key,
                "Sintel",
                Some("Episode 5"),
                "https://bitdash-a.akamaihd.net/content/sintel/hls/playlist.m3u8",
                StreamType::Hls,
                &QualityBadge::Fhd1080p,
                MediaCategory::Series,
                None,
                0.0,
            )
            .expect("record ep 5 rewatch");
        assert!(rewatch.completed);
        assert_eq!(rewatch.position_secs, 0.0);
    }
}
