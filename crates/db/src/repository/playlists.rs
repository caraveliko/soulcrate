use crate::pool::SqliteDb;
use chrono::Utc;
use soulcrate_core::{
    CoreError, CoreResult, FavoriteKind, Playlist, PlaylistCreateRequest, PlaylistKind,
    PlaylistWithTracks, TrackPage, TrackQuery,
};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use super::helpers::{db_err, fmt_dt, parse_dt, parse_uuid, row_to_track_list_item};

impl SqliteDb {
    fn row_to_playlist(row: &SqliteRow) -> CoreResult<Playlist> {
        let id_str: String = row.try_get("id").map_err(db_err)?;
        let kind_str: String = row.try_get("kind").map_err(db_err)?;
        let kind = PlaylistKind::from_str_lossy(&kind_str)
            .ok_or_else(|| CoreError::Database(format!("invalid playlist kind: {kind_str}")))?;
        let filter_json: Option<String> = row.try_get("filter_json").map_err(db_err)?;
        let filter = filter_json
            .as_deref()
            .map(serde_json::from_str::<TrackQuery>)
            .transpose()
            .map_err(|e| CoreError::Database(format!("invalid playlist filter: {e}")))?;
        let created_str: String = row.try_get("created_at").map_err(db_err)?;
        let updated_str: String = row.try_get("updated_at").map_err(db_err)?;
        Ok(Playlist {
            id: parse_uuid(&id_str)?,
            name: row.try_get("name").map_err(db_err)?,
            description: row.try_get("description").map_err(db_err)?,
            kind,
            filter,
            track_count: 0,
            created_at: parse_dt(&created_str)?,
            updated_at: parse_dt(&updated_str)?,
        })
    }

    async fn smart_playlist_tracks(&self, filter: Option<&TrackQuery>) -> CoreResult<TrackPage> {
        let mut query = filter.cloned().unwrap_or_default();
        query.offset = 0;
        query.limit = query.limit.clamp(1, 500);
        self.list_tracks_page(&query).await
    }

    async fn playlist_track_count(&self, playlist: &Playlist) -> CoreResult<i64> {
        match playlist.kind {
            PlaylistKind::Smart => Ok(self
                .smart_playlist_tracks(playlist.filter.as_ref())
                .await?
                .total),
            PlaylistKind::Static => {
                let count: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM playlist_items pi JOIN tracks t ON t.id = pi.track_id \
                     WHERE pi.playlist_id = ?1 AND t.missing_at IS NULL",
                )
                .bind(playlist.id.to_string())
                .fetch_one(self.pool())
                .await
                .map_err(db_err)?;
                Ok(count)
            }
        }
    }

    pub async fn list_playlists(&self) -> CoreResult<Vec<Playlist>> {
        let rows =
            sqlx::query("SELECT * FROM playlists ORDER BY name COLLATE NOCASE ASC, created_at ASC")
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let mut playlist = Self::row_to_playlist(&row)?;
            playlist.track_count = self.playlist_track_count(&playlist).await?;
            out.push(playlist);
        }
        Ok(out)
    }

    pub async fn create_playlist(&self, req: &PlaylistCreateRequest) -> CoreResult<Playlist> {
        let name = req.name.trim();
        if name.is_empty() {
            return Err(CoreError::InvalidInput(
                "playlist name cannot be empty".to_string(),
            ));
        }
        let exists: i64 = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM playlists WHERE name = ?1 COLLATE NOCASE)",
        )
        .bind(name)
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        if exists != 0 {
            return Err(CoreError::InvalidInput(format!(
                "playlist '{name}' already exists"
            )));
        }

        let kind = req.kind;
        let description = req
            .description
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_string);
        let filter = match kind {
            PlaylistKind::Smart => Some(req.filter.clone().unwrap_or_default()),
            PlaylistKind::Static => None,
        };
        let filter_json = filter
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        let now = Utc::now();
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO playlists (id, name, description, kind, filter_json, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(id.to_string())
        .bind(name)
        .bind(&description)
        .bind(kind.as_str())
        .bind(&filter_json)
        .bind(fmt_dt(now))
        .bind(fmt_dt(now))
        .execute(self.pool())
        .await
        .map_err(db_err)?;

        let mut playlist = Playlist {
            id,
            name: name.to_string(),
            description,
            kind,
            filter,
            track_count: 0,
            created_at: now,
            updated_at: now,
        };
        playlist.track_count = self.playlist_track_count(&playlist).await?;
        Ok(playlist)
    }

    #[allow(clippy::too_many_lines)]
    pub async fn get_playlist(&self, playlist_id: Uuid) -> CoreResult<Option<PlaylistWithTracks>> {
        let row = sqlx::query("SELECT * FROM playlists WHERE id = ?1")
            .bind(playlist_id.to_string())
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let mut playlist = Self::row_to_playlist(&row)?;
        let (items, total) = match playlist.kind {
            PlaylistKind::Smart => {
                let page = self.smart_playlist_tracks(playlist.filter.as_ref()).await?;
                (page.items, page.total)
            }
            PlaylistKind::Static => {
                let rows = sqlx::query(
                    "SELECT t.*, a.title AS album_title, a.album_artist AS album_artist, \
                            a.year AS album_year, a.format AS album_format, \
                            a.is_lossless AS album_is_lossless, \
                            COALESCE((SELECT 1 FROM favorites f WHERE f.item_type = 'track' AND f.item_id = t.id), 0) AS is_favorite, \
                            (SELECT r.rating FROM ratings r WHERE r.item_type = 'track' AND r.item_id = t.id) AS rating, \
                            NULL AS snippet \
                     FROM playlist_items pi \
                     JOIN tracks t ON t.id = pi.track_id \
                     JOIN albums a ON a.id = t.album_id \
                     WHERE pi.playlist_id = ?1 AND t.missing_at IS NULL \
                     ORDER BY pi.position ASC",
                )
                .bind(playlist_id.to_string())
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?;
                let items = rows
                    .iter()
                    .map(row_to_track_list_item)
                    .collect::<CoreResult<Vec<_>>>()?;
                let total = i64::try_from(items.len()).unwrap_or(0);
                (items, total)
            }
        };
        playlist.track_count = total;
        Ok(Some(PlaylistWithTracks {
            playlist,
            items,
            total,
        }))
    }

    pub async fn delete_playlist(&self, playlist_id: Uuid) -> CoreResult<()> {
        let res = sqlx::query("DELETE FROM playlists WHERE id = ?1")
            .bind(playlist_id.to_string())
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Err(CoreError::NotFound(format!(
                "playlist {playlist_id} not found"
            )));
        }
        Ok(())
    }

    pub async fn add_tracks_to_playlist(
        &self,
        playlist_id: Uuid,
        track_ids: &[Uuid],
    ) -> CoreResult<PlaylistWithTracks> {
        let row = sqlx::query("SELECT * FROM playlists WHERE id = ?1")
            .bind(playlist_id.to_string())
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Err(CoreError::NotFound(format!(
                "playlist {playlist_id} not found"
            )));
        };
        let playlist = Self::row_to_playlist(&row)?;
        if playlist.kind != PlaylistKind::Static {
            return Err(CoreError::InvalidInput(
                "cannot add tracks to a smart playlist".to_string(),
            ));
        }

        let mut tx = self.pool().begin().await.map_err(db_err)?;
        let max_pos: Option<i64> =
            sqlx::query_scalar("SELECT MAX(position) FROM playlist_items WHERE playlist_id = ?1")
                .bind(playlist_id.to_string())
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
        let mut next_pos = max_pos.map_or(0, |p| p + 1);
        let now = fmt_dt(Utc::now());
        for track_id in track_ids {
            let res = sqlx::query(
                "INSERT OR IGNORE INTO playlist_items (playlist_id, track_id, position, added_at) \
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(playlist_id.to_string())
            .bind(track_id.to_string())
            .bind(next_pos)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            if res.rows_affected() > 0 {
                next_pos += 1;
            }
        }
        tx.commit().await.map_err(db_err)?;

        self.get_playlist(playlist_id)
            .await?
            .ok_or_else(|| CoreError::NotFound(format!("playlist {playlist_id} not found")))
    }

    pub async fn remove_track_from_playlist(
        &self,
        playlist_id: Uuid,
        track_id: Uuid,
    ) -> CoreResult<PlaylistWithTracks> {
        let exists: i64 =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM playlists WHERE id = ?1)")
                .bind(playlist_id.to_string())
                .fetch_one(self.pool())
                .await
                .map_err(db_err)?;
        if exists == 0 {
            return Err(CoreError::NotFound(format!(
                "playlist {playlist_id} not found"
            )));
        }
        sqlx::query("DELETE FROM playlist_items WHERE playlist_id = ?1 AND track_id = ?2")
            .bind(playlist_id.to_string())
            .bind(track_id.to_string())
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        self.get_playlist(playlist_id)
            .await?
            .ok_or_else(|| CoreError::NotFound(format!("playlist {playlist_id} not found")))
    }

    async fn ensure_item_exists(&self, item_type: FavoriteKind, item_id: Uuid) -> CoreResult<()> {
        let table = match item_type {
            FavoriteKind::Track => "tracks",
            FavoriteKind::Album => "albums",
        };
        let exists: i64 = sqlx::query_scalar(&format!(
            "SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"
        ))
        .bind(item_id.to_string())
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        if exists == 0 {
            return Err(CoreError::NotFound(format!(
                "{} {item_id} not found",
                item_type.as_str()
            )));
        }
        Ok(())
    }

    pub async fn set_favorite(
        &self,
        item_type: FavoriteKind,
        item_id: Uuid,
        favorite: bool,
    ) -> CoreResult<()> {
        self.ensure_item_exists(item_type, item_id).await?;
        if favorite {
            let now = fmt_dt(Utc::now());
            sqlx::query(
                "INSERT OR IGNORE INTO favorites (item_type, item_id, created_at) VALUES (?1, ?2, ?3)",
            )
            .bind(item_type.as_str())
            .bind(item_id.to_string())
            .bind(&now)
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        } else {
            sqlx::query("DELETE FROM favorites WHERE item_type = ?1 AND item_id = ?2")
                .bind(item_type.as_str())
                .bind(item_id.to_string())
                .execute(self.pool())
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }

    pub async fn set_rating(
        &self,
        item_type: FavoriteKind,
        item_id: Uuid,
        rating: Option<i32>,
    ) -> CoreResult<()> {
        self.ensure_item_exists(item_type, item_id).await?;
        if let Some(value) = rating {
            if !(1..=5).contains(&value) {
                return Err(CoreError::InvalidInput(
                    "rating must be between 1 and 5".to_string(),
                ));
            }
            let now = fmt_dt(Utc::now());
            sqlx::query(
                "INSERT INTO ratings (item_type, item_id, rating, updated_at) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(item_type, item_id) DO UPDATE SET rating = excluded.rating, updated_at = excluded.updated_at",
            )
            .bind(item_type.as_str())
            .bind(item_id.to_string())
            .bind(value)
            .bind(&now)
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        } else {
            sqlx::query("DELETE FROM ratings WHERE item_type = ?1 AND item_id = ?2")
                .bind(item_type.as_str())
                .bind(item_id.to_string())
                .execute(self.pool())
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }
}
