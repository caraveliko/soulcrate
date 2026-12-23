use crate::pool::SqliteDb;
use chrono::{DateTime, Utc};
use soulcrate_core::{CoreError, CoreResult, DownloadRecord, DownloadStatus, ReviewQueueItem};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use super::helpers::{db_err, fmt_dt, parse_dt, parse_opt_dt, parse_uuid};

impl SqliteDb {
    pub async fn upsert_download(&self, dl: &DownloadRecord) -> CoreResult<()> {
        sqlx::query(
            r"
            INSERT INTO downloads (
                id, batch_id, soulseek_username, remote_path, staging_path,
                total_bytes, downloaded_bytes, resume_offset_bytes, status,
                priority, retry_count, max_retries, next_retry_at, error_message,
                conversion_profile, album_id, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
                ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18
            )
            ON CONFLICT(id) DO UPDATE SET
                staging_path = excluded.staging_path,
                total_bytes = excluded.total_bytes,
                downloaded_bytes = excluded.downloaded_bytes,
                resume_offset_bytes = excluded.resume_offset_bytes,
                status = excluded.status,
                priority = excluded.priority,
                retry_count = excluded.retry_count,
                next_retry_at = excluded.next_retry_at,
                error_message = excluded.error_message,
                album_id = excluded.album_id,
                updated_at = excluded.updated_at
            ",
        )
        .bind(dl.id.to_string())
        .bind(&dl.batch_id)
        .bind(&dl.soulseek_username)
        .bind(&dl.remote_path)
        .bind(&dl.staging_path)
        .bind(dl.total_bytes)
        .bind(dl.downloaded_bytes)
        .bind(dl.resume_offset_bytes)
        .bind(dl.status.as_str())
        .bind(dl.priority)
        .bind(dl.retry_count)
        .bind(dl.max_retries)
        .bind(dl.next_retry_at.map(fmt_dt))
        .bind(&dl.error_message)
        .bind(&dl.conversion_profile)
        .bind(dl.album_id.map(|u| u.to_string()))
        .bind(fmt_dt(dl.created_at))
        .bind(fmt_dt(dl.updated_at))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn update_download_progress(
        &self,
        download_id: Uuid,
        downloaded_bytes: i64,
        resume_offset_bytes: i64,
        status: DownloadStatus,
    ) -> CoreResult<()> {
        sqlx::query(
            r"
            UPDATE downloads
            SET downloaded_bytes = ?2,
                resume_offset_bytes = ?3,
                status = ?4,
                updated_at = ?5
            WHERE id = ?1
            ",
        )
        .bind(download_id.to_string())
        .bind(downloaded_bytes)
        .bind(resume_offset_bytes)
        .bind(status.as_str())
        .bind(fmt_dt(Utc::now()))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn get_download(&self, download_id: Uuid) -> CoreResult<Option<DownloadRecord>> {
        let row = sqlx::query("SELECT * FROM downloads WHERE id = ?1")
            .bind(download_id.to_string())
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;

        let Some(row) = row else {
            return Ok(None);
        };

        let id_str: String = row.try_get("id").map_err(db_err)?;
        let status_str: String = row.try_get("status").map_err(db_err)?;
        let next_retry_str: Option<String> = row.try_get("next_retry_at").map_err(db_err)?;
        let album_id_str: Option<String> = row.try_get("album_id").map_err(db_err)?;
        let created_str: String = row.try_get("created_at").map_err(db_err)?;
        let updated_str: String = row.try_get("updated_at").map_err(db_err)?;

        Ok(Some(DownloadRecord {
            id: parse_uuid(&id_str)?,
            batch_id: row.try_get("batch_id").map_err(db_err)?,
            soulseek_username: row.try_get("soulseek_username").map_err(db_err)?,
            remote_path: row.try_get("remote_path").map_err(db_err)?,
            staging_path: row.try_get("staging_path").map_err(db_err)?,
            total_bytes: row.try_get("total_bytes").map_err(db_err)?,
            downloaded_bytes: row.try_get("downloaded_bytes").map_err(db_err)?,
            resume_offset_bytes: row.try_get("resume_offset_bytes").map_err(db_err)?,
            status: DownloadStatus::from_str_lossy(&status_str).unwrap_or(DownloadStatus::Failed),
            priority: row.try_get("priority").map_err(db_err)?,
            retry_count: row.try_get("retry_count").map_err(db_err)?,
            max_retries: row.try_get("max_retries").map_err(db_err)?,
            next_retry_at: parse_opt_dt(next_retry_str)?,
            error_message: row.try_get("error_message").map_err(db_err)?,
            conversion_profile: row.try_get("conversion_profile").map_err(db_err)?,
            album_id: album_id_str.as_deref().map(parse_uuid).transpose()?,
            created_at: parse_dt(&created_str)?,
            updated_at: parse_dt(&updated_str)?,
        }))
    }

    pub async fn enqueue_review(&self, item: &ReviewQueueItem) -> CoreResult<()> {
        sqlx::query(
            r"
            INSERT INTO review_queue (
                id, batch_id, staging_dir, detected_artist, detected_album,
                track_count, best_score, candidates_json, status,
                selected_release_id, created_at, resolved_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(batch_id) DO UPDATE SET
                best_score = excluded.best_score,
                candidates_json = excluded.candidates_json,
                status = excluded.status
            ",
        )
        .bind(item.id.to_string())
        .bind(&item.batch_id)
        .bind(&item.staging_dir)
        .bind(&item.detected_artist)
        .bind(&item.detected_album)
        .bind(item.track_count)
        .bind(item.best_score)
        .bind(&item.candidates_json)
        .bind(&item.status)
        .bind(item.selected_release_id)
        .bind(fmt_dt(item.created_at))
        .bind(item.resolved_at.map(fmt_dt))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn list_pending_reviews(&self) -> CoreResult<Vec<ReviewQueueItem>> {
        let rows = sqlx::query(
            "SELECT * FROM review_queue WHERE status = 'pending' ORDER BY created_at ASC",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let id_str: String = row.try_get("id").map_err(db_err)?;
            let created_str: String = row.try_get("created_at").map_err(db_err)?;
            let resolved_str: Option<String> = row.try_get("resolved_at").map_err(db_err)?;
            items.push(ReviewQueueItem {
                id: parse_uuid(&id_str)?,
                batch_id: row.try_get("batch_id").map_err(db_err)?,
                staging_dir: row.try_get("staging_dir").map_err(db_err)?,
                detected_artist: row.try_get("detected_artist").map_err(db_err)?,
                detected_album: row.try_get("detected_album").map_err(db_err)?,
                track_count: row.try_get("track_count").map_err(db_err)?,
                best_score: row.try_get("best_score").map_err(db_err)?,
                candidates_json: row.try_get("candidates_json").map_err(db_err)?,
                status: row.try_get("status").map_err(db_err)?,
                selected_release_id: row.try_get("selected_release_id").map_err(db_err)?,
                created_at: parse_dt(&created_str)?,
                resolved_at: parse_opt_dt(resolved_str)?,
            });
        }
        Ok(items)
    }

    pub async fn set_discogs_cache(
        &self,
        cache_key: &str,
        payload_json: &str,
        etag: Option<&str>,
        expires_at: DateTime<Utc>,
    ) -> CoreResult<()> {
        sqlx::query(
            r"
            INSERT INTO discogs_cache (cache_key, payload_json, etag, fetched_at, expires_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(cache_key) DO UPDATE SET
                payload_json = excluded.payload_json,
                etag = excluded.etag,
                fetched_at = excluded.fetched_at,
                expires_at = excluded.expires_at
            ",
        )
        .bind(cache_key)
        .bind(payload_json)
        .bind(etag)
        .bind(fmt_dt(Utc::now()))
        .bind(fmt_dt(expires_at))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn get_discogs_cache(&self, cache_key: &str) -> CoreResult<Option<String>> {
        let now = fmt_dt(Utc::now());
        let payload: Option<String> = sqlx::query_scalar(
            "SELECT payload_json FROM discogs_cache WHERE cache_key = ?1 AND expires_at > ?2",
        )
        .bind(cache_key)
        .bind(now)
        .fetch_optional(self.pool())
        .await
        .map_err(db_err)?;
        Ok(payload)
    }

    pub async fn resolve_review(
        &self,
        review_id: Uuid,
        status: &str,
        selected_release_id: Option<i64>,
    ) -> CoreResult<()> {
        if status != "approved" && status != "rejected" {
            return Err(CoreError::InvalidInput(format!(
                "invalid review status: {status}"
            )));
        }
        let res = sqlx::query(
            "UPDATE review_queue SET status = ?1, selected_release_id = ?2, resolved_at = ?3 WHERE id = ?4",
        )
        .bind(status)
        .bind(selected_release_id)
        .bind(fmt_dt(Utc::now()))
        .bind(review_id.to_string())
        .execute(self.pool())
        .await
        .map_err(db_err)?;

        if res.rows_affected() == 0 {
            return Err(CoreError::NotFound(format!("review {review_id} not found")));
        }
        Ok(())
    }

    pub async fn list_downloads(&self) -> CoreResult<Vec<DownloadRecord>> {
        let rows = sqlx::query(
            "SELECT * FROM downloads ORDER BY priority DESC, created_at DESC LIMIT 200",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id_str: String = row.try_get("id").map_err(db_err)?;
            let status_str: String = row.try_get("status").map_err(db_err)?;
            let next_retry_str: Option<String> = row.try_get("next_retry_at").map_err(db_err)?;
            let album_id_str: Option<String> = row.try_get("album_id").map_err(db_err)?;
            let created_str: String = row.try_get("created_at").map_err(db_err)?;
            let updated_str: String = row.try_get("updated_at").map_err(db_err)?;
            let status = DownloadStatus::from_str_lossy(&status_str).ok_or_else(|| {
                CoreError::Database(format!("invalid download status: {status_str}"))
            })?;

            out.push(DownloadRecord {
                id: parse_uuid(&id_str)?,
                batch_id: row.try_get("batch_id").map_err(db_err)?,
                soulseek_username: row.try_get("soulseek_username").map_err(db_err)?,
                remote_path: row.try_get("remote_path").map_err(db_err)?,
                staging_path: row.try_get("staging_path").map_err(db_err)?,
                total_bytes: row.try_get("total_bytes").map_err(db_err)?,
                downloaded_bytes: row.try_get("downloaded_bytes").map_err(db_err)?,
                resume_offset_bytes: row.try_get("resume_offset_bytes").map_err(db_err)?,
                status,
                priority: row.try_get("priority").map_err(db_err)?,
                retry_count: row.try_get("retry_count").map_err(db_err)?,
                max_retries: row.try_get("max_retries").map_err(db_err)?,
                next_retry_at: parse_opt_dt(next_retry_str)?,
                error_message: row.try_get("error_message").map_err(db_err)?,
                conversion_profile: row.try_get("conversion_profile").map_err(db_err)?,
                album_id: album_id_str.map(|s| parse_uuid(&s)).transpose()?,
                created_at: parse_dt(&created_str)?,
                updated_at: parse_dt(&updated_str)?,
            });
        }
        Ok(out)
    }
}

fn row_to_download_record(row: &SqliteRow) -> CoreResult<DownloadRecord> {
    let id_str: String = row.try_get("id").map_err(db_err)?;
    let status_str: String = row.try_get("status").map_err(db_err)?;
    let next_retry_str: Option<String> = row.try_get("next_retry_at").map_err(db_err)?;
    let album_id_str: Option<String> = row.try_get("album_id").map_err(db_err)?;
    let created_str: String = row.try_get("created_at").map_err(db_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(db_err)?;
    let status = DownloadStatus::from_str_lossy(&status_str)
        .ok_or_else(|| CoreError::Database(format!("invalid download status: {status_str}")))?;
    Ok(DownloadRecord {
        id: parse_uuid(&id_str)?,
        batch_id: row.try_get("batch_id").map_err(db_err)?,
        soulseek_username: row.try_get("soulseek_username").map_err(db_err)?,
        remote_path: row.try_get("remote_path").map_err(db_err)?,
        staging_path: row.try_get("staging_path").map_err(db_err)?,
        total_bytes: row.try_get("total_bytes").map_err(db_err)?,
        downloaded_bytes: row.try_get("downloaded_bytes").map_err(db_err)?,
        resume_offset_bytes: row.try_get("resume_offset_bytes").map_err(db_err)?,
        status,
        priority: row.try_get("priority").map_err(db_err)?,
        retry_count: row.try_get("retry_count").map_err(db_err)?,
        max_retries: row.try_get("max_retries").map_err(db_err)?,
        next_retry_at: parse_opt_dt(next_retry_str)?,
        error_message: row.try_get("error_message").map_err(db_err)?,
        conversion_profile: row.try_get("conversion_profile").map_err(db_err)?,
        album_id: album_id_str.as_deref().map(parse_uuid).transpose()?,
        created_at: parse_dt(&created_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn row_to_review_item(row: &SqliteRow) -> CoreResult<ReviewQueueItem> {
    let id_str: String = row.try_get("id").map_err(db_err)?;
    let created_str: String = row.try_get("created_at").map_err(db_err)?;
    let resolved_str: Option<String> = row.try_get("resolved_at").map_err(db_err)?;
    Ok(ReviewQueueItem {
        id: parse_uuid(&id_str)?,
        batch_id: row.try_get("batch_id").map_err(db_err)?,
        staging_dir: row.try_get("staging_dir").map_err(db_err)?,
        detected_artist: row.try_get("detected_artist").map_err(db_err)?,
        detected_album: row.try_get("detected_album").map_err(db_err)?,
        track_count: row.try_get("track_count").map_err(db_err)?,
        best_score: row.try_get("best_score").map_err(db_err)?,
        candidates_json: row.try_get("candidates_json").map_err(db_err)?,
        status: row.try_get("status").map_err(db_err)?,
        selected_release_id: row.try_get("selected_release_id").map_err(db_err)?,
        created_at: parse_dt(&created_str)?,
        resolved_at: parse_opt_dt(resolved_str)?,
    })
}

/// Download pipeline helpers: staging path, status transitions, batch queries and reviews.
impl SqliteDb {
    /// Persists the final path of a completed download (after the `.part` rename).
    pub async fn update_download_staging_path(
        &self,
        download_id: Uuid,
        staging_path: &str,
    ) -> CoreResult<()> {
        sqlx::query("UPDATE downloads SET staging_path = ?2, updated_at = ?3 WHERE id = ?1")
            .bind(download_id.to_string())
            .bind(staging_path)
            .bind(fmt_dt(Utc::now()))
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Updates only the status (and optional error message) of a download.
    pub async fn set_download_status(
        &self,
        download_id: Uuid,
        status: DownloadStatus,
        error_message: Option<&str>,
    ) -> CoreResult<()> {
        sqlx::query(
            "UPDATE downloads SET status = ?2, error_message = ?3, updated_at = ?4 WHERE id = ?1",
        )
        .bind(download_id.to_string())
        .bind(status.as_str())
        .bind(error_message)
        .bind(fmt_dt(Utc::now()))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn list_downloads_by_batch(&self, batch_id: &str) -> CoreResult<Vec<DownloadRecord>> {
        let rows =
            sqlx::query("SELECT * FROM downloads WHERE batch_id = ?1 ORDER BY created_at ASC")
                .bind(batch_id)
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?;
        rows.iter().map(row_to_download_record).collect()
    }

    pub async fn get_review(&self, review_id: Uuid) -> CoreResult<Option<ReviewQueueItem>> {
        let row = sqlx::query("SELECT * FROM review_queue WHERE id = ?1")
            .bind(review_id.to_string())
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;
        row.as_ref().map(row_to_review_item).transpose()
    }
}
