use super::*;

impl Database {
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
