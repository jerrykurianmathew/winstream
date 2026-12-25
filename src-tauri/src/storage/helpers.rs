use super::*;

pub(super) fn resolve_db_path(app_data_dir: &Path) -> (PathBuf, bool) {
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

pub(super) fn resolve_primary_stream(item: &crate::models::MediaItem) -> (StreamType, Option<String>, QualityBadge) {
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

pub(super) fn insert_stream_source(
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

pub(super) fn rebuild_fts(tx: &rusqlite::Transaction<'_>) -> Result<(), AppError> {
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

pub(super) fn build_fts_query(raw: &str) -> Option<String> {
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

pub(super) fn ensure_media_items_columns(conn: &Connection) -> Result<(), AppError> {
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
        ("is_anime", "INTEGER"),
    ];
    for (col, ddl) in additions {
        if !existing.contains(col) {
            conn.execute(
                &format!("ALTER TABLE media_items ADD COLUMN {col} {ddl}"),
                [],
            )?;
        }
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_media_items_plugin_category
            ON media_items(plugin_id, category, sort_order);
         CREATE INDEX IF NOT EXISTS idx_media_items_section
            ON media_items(section);",
    )?;
    Ok(())
}

pub(super) fn ensure_watch_history_columns(conn: &Connection) -> Result<(), AppError> {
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
            ON watch_history(progress_dirty, updated_at);
         CREATE INDEX IF NOT EXISTS idx_watch_history_played_at
            ON watch_history(played_at DESC);",
    )?;
    Ok(())
}

pub(super) fn parse_season_episode(episode_key: &str) -> (Option<i64>, Option<i64>) {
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

pub(super) fn map_catalog_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CatalogItem> {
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

pub(super) fn query_latest_progress(
    conn: &Connection,
    plugin_id: &str,
    item_id: &str,
) -> Result<Option<(f64, f64, bool, String)>, AppError> {
    conn.query_row(
        "SELECT position_secs, duration_secs, completed, episode_key
         FROM watch_history
         WHERE plugin_id = ?1 AND item_id = ?2 AND deleted_at IS NULL
         ORDER BY played_at DESC
         LIMIT 1",
        params![plugin_id, item_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0, row.get(3)?)),
    )
    .optional()
    .map_err(AppError::from)
}

pub(super) type LatestProgressEntry = (f64, f64, bool, String);
pub(super) type LatestProgressMap = HashMap<(String, String), LatestProgressEntry>;
pub(super) type ItemSourcesBundle = (Vec<StreamSource>, HashMap<(u32, u32), Vec<StreamSource>>);

pub(super) fn query_all_latest_progress(conn: &Connection) -> Result<LatestProgressMap, AppError> {
    let mut stmt = conn.prepare(
        "SELECT plugin_id, item_id, position_secs, duration_secs, completed, episode_key
         FROM watch_history
         WHERE deleted_at IS NULL
         ORDER BY played_at DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, f64>(2)?,
            row.get::<_, f64>(3)?,
            row.get::<_, i64>(4)? != 0,
            row.get::<_, String>(5)?,
        ))
    })?;
    let mut map = HashMap::new();
    for r in rows {
        let (plugin_id, item_id, pos, dur, comp, ep_key) = r?;
        map.entry((plugin_id, item_id))
            .or_insert((pos, dur, comp, ep_key));
    }
    Ok(map)
}

pub(super) fn query_episode_progress_map_conn(
    conn: &Connection,
    plugin_id: &str,
    item_id: &str,
) -> Result<HashMap<String, (f64, f64, bool)>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT episode_key, position_secs, duration_secs, completed
         FROM watch_history
         WHERE plugin_id = ?1 AND item_id = ?2 AND episode_key != '' AND deleted_at IS NULL",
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

pub(super) fn query_all_sources_for_item(
    conn: &Connection,
    plugin_id: &str,
    item_id: &str,
) -> Result<ItemSourcesBundle, AppError> {
    let mut stmt = conn.prepare(
        "SELECT season_num, episode_num, label, url, stream_type, quality, headers_json, subtitles_json
         FROM stream_sources
         WHERE plugin_id = ?1 AND item_id = ?2
         ORDER BY id ASC",
    )?;
    let rows = stmt.query_map(params![plugin_id, item_id], |row| {
        let season_num: Option<i64> = row.get(0)?;
        let episode_num: Option<i64> = row.get(1)?;
        let st: String = row.get(4)?;
        let q: String = row.get(5)?;
        let h_json: Option<String> = row.get(6)?;
        let s_json: Option<String> = row.get(7)?;
        let headers: Option<HashMap<String, String>> =
            h_json.and_then(|s| serde_json::from_str(&s).ok());
        let subtitles: Option<Vec<SubtitleTrack>> =
            s_json.and_then(|s| serde_json::from_str(&s).ok());
        Ok((
            season_num,
            episode_num,
            StreamSource {
                label: row.get(2)?,
                url: row.get(3)?,
                stream_type: StreamType::from_db(&st),
                quality: QualityBadge::from_db(&q),
                headers,
                subtitles,
            },
        ))
    })?;

    let mut root_sources = Vec::new();
    let mut ep_sources: HashMap<(u32, u32), Vec<StreamSource>> = HashMap::new();
    for r in rows {
        let (s, e, src) = r?;
        match (s, e) {
            (Some(sn), Some(en)) if sn >= 0 && en >= 0 => {
                ep_sources
                    .entry((sn as u32, en as u32))
                    .or_default()
                    .push(src);
            }
            _ => root_sources.push(src),
        }
    }
    Ok((root_sources, ep_sources))
}

pub(super) fn normalize_title(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

pub(super) struct CatalogLookupIndex<'a> {
    catalog: &'a [CatalogItem],
    by_simkl: HashMap<u64, usize>,
    by_imdb: HashMap<&'a str, usize>,
    by_tmdb: HashMap<u64, usize>,
    by_mal: HashMap<u64, usize>,
    by_norm_title: HashMap<String, Vec<usize>>,
}

impl<'a> CatalogLookupIndex<'a> {
    pub(super) fn new(catalog: &'a [CatalogItem]) -> Self {
        let mut by_simkl = HashMap::new();
        let mut by_imdb = HashMap::new();
        let mut by_tmdb = HashMap::new();
        let mut by_mal = HashMap::new();
        let mut by_norm_title: HashMap<String, Vec<usize>> = HashMap::new();

        for (idx, item) in catalog.iter().enumerate() {
            if let Some(id) = item.external_ids.simkl_id {
                by_simkl.entry(id).or_insert(idx);
            }
            if let Some(ref imdb) = item.external_ids.imdb_id {
                by_imdb.entry(imdb.as_str()).or_insert(idx);
            }
            if let Some(id) = item.external_ids.tmdb_id {
                by_tmdb.entry(id).or_insert(idx);
            }
            if let Some(id) = item.external_ids.mal_id {
                by_mal.entry(id).or_insert(idx);
            }
            let norm = normalize_title(&item.title);
            if !norm.is_empty() {
                by_norm_title.entry(norm).or_default().push(idx);
            }
        }

        Self {
            catalog,
            by_simkl,
            by_imdb,
            by_tmdb,
            by_mal,
            by_norm_title,
        }
    }

    pub(super) fn find(&self, simkl: &SimklListItem) -> Option<CatalogItem> {
        if let Some(&idx) = self.by_simkl.get(&simkl.simkl_id) {
            return Some(self.catalog[idx].clone());
        }
        if let Some(ref imdb) = simkl.imdb_id {
            if let Some(&idx) = self.by_imdb.get(imdb.as_str()) {
                return Some(self.catalog[idx].clone());
            }
        }
        if let Some(tmdb) = simkl.tmdb_id {
            if let Some(&idx) = self.by_tmdb.get(&tmdb) {
                return Some(self.catalog[idx].clone());
            }
        }
        if let Some(mal) = simkl.mal_id {
            if let Some(&idx) = self.by_mal.get(&mal) {
                return Some(self.catalog[idx].clone());
            }
        }
        let target = normalize_title(&simkl.title);
        if let Some(indices) = self.by_norm_title.get(&target) {
            for &idx in indices {
                let candidate = &self.catalog[idx];
                let year_ok = match (candidate.year, simkl.year) {
                    (Some(a), Some(b)) => (a - b).abs() <= 1,
                    _ => true,
                };
                if year_ok {
                    return Some(candidate.clone());
                }
            }
        }
        None
    }
}

pub(super) fn lookup_simkl_status(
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

