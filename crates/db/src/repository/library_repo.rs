use crate::pool::SqliteDb;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use soulcrate_core::{
    Album, AlbumWithTracks, CoreError, CoreResult, LibraryRepository, LibraryRoot,
    MutationFileRecord, MutationPlanFilter, MutationPlanRecord, MutationPlanSummary, PlayableTrack,
    ScanRun, SearchHit, Tag, TagKind, Track, TrackListItem,
};
use sqlx::Row;
use std::collections::HashMap;
use uuid::Uuid;

use super::helpers::{
    db_err, descendant_like_pattern, fmt_dt, parse_fts_terms, parse_uuid, row_to_album,
    row_to_library_root, row_to_mutation_file, row_to_mutation_plan, row_to_mutation_plan_summary,
    row_to_scan_run, row_to_track,
};

#[async_trait]
impl LibraryRepository for SqliteDb {
    #[allow(clippy::too_many_lines)]
    async fn upsert_album(&self, album: &Album, tracks: &[Track], tags: &[Tag]) -> CoreResult<()> {
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        let scanned_at = Utc::now();

        sqlx::query("DELETE FROM albums WHERE root_path = ?1 AND id != ?2")
            .bind(&album.root_path)
            .bind(album.id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

        sqlx::query(
            r"
            INSERT INTO albums (
                id, album_artist, title, normalized_key, year, release_date, format, is_lossless,
                total_discs, total_tracks, total_duration_ms, root_path, cover_path, cover_hash,
                discogs_release_id, discogs_master_id, label, catalog_number, match_score,
                added_at, updated_at, last_scanned_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)
            ON CONFLICT(id) DO UPDATE SET
                album_artist = excluded.album_artist,
                title = excluded.title,
                normalized_key = excluded.normalized_key,
                year = excluded.year,
                release_date = excluded.release_date,
                format = excluded.format,
                is_lossless = excluded.is_lossless,
                total_discs = excluded.total_discs,
                total_tracks = excluded.total_tracks,
                total_duration_ms = excluded.total_duration_ms,
                root_path = excluded.root_path,
                cover_path = excluded.cover_path,
                cover_hash = excluded.cover_hash,
                discogs_release_id = excluded.discogs_release_id,
                discogs_master_id = excluded.discogs_master_id,
                label = excluded.label,
                catalog_number = excluded.catalog_number,
                match_score = excluded.match_score,
                updated_at = excluded.updated_at,
                last_scanned_at = excluded.last_scanned_at
            WHERE albums.album_artist IS NOT excluded.album_artist
                OR albums.title IS NOT excluded.title
                OR albums.normalized_key IS NOT excluded.normalized_key
                OR albums.year IS NOT excluded.year
                OR albums.release_date IS NOT excluded.release_date
                OR albums.format IS NOT excluded.format
                OR albums.is_lossless IS NOT excluded.is_lossless
                OR albums.total_discs IS NOT excluded.total_discs
                OR albums.total_tracks IS NOT excluded.total_tracks
                OR albums.total_duration_ms IS NOT excluded.total_duration_ms
                OR albums.root_path IS NOT excluded.root_path
                OR albums.cover_path IS NOT excluded.cover_path
                OR albums.cover_hash IS NOT excluded.cover_hash
                OR albums.discogs_release_id IS NOT excluded.discogs_release_id
                OR albums.discogs_master_id IS NOT excluded.discogs_master_id
                OR albums.label IS NOT excluded.label
                OR albums.catalog_number IS NOT excluded.catalog_number
                OR albums.match_score IS NOT excluded.match_score
            ",
        )
        .bind(album.id.to_string())
        .bind(&album.album_artist)
        .bind(&album.title)
        .bind(&album.normalized_key)
        .bind(album.year)
        .bind(&album.release_date)
        .bind(&album.format)
        .bind(i32::from(album.is_lossless))
        .bind(album.total_discs)
        .bind(album.total_tracks)
        .bind(album.total_duration_ms)
        .bind(&album.root_path)
        .bind(&album.cover_path)
        .bind(&album.cover_hash)
        .bind(album.discogs_release_id)
        .bind(album.discogs_master_id)
        .bind(&album.label)
        .bind(&album.catalog_number)
        .bind(album.match_score)
        .bind(fmt_dt(album.added_at))
        .bind(fmt_dt(album.updated_at))
        .bind(fmt_dt(scanned_at))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        // Always refresh the scan timestamp without touching content columns
        // (avoids firing the FTS refresh trigger for unchanged albums).
        sqlx::query("UPDATE albums SET last_scanned_at = ?1 WHERE id = ?2")
            .bind(fmt_dt(scanned_at))
            .bind(album.id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

        for track in tracks {
            sqlx::query(
                r"
                INSERT INTO tracks (
                    id, album_id, disc_number, track_number, title, artist, duration_ms,
                    file_path, file_size_bytes, file_mtime_unix, xxh3_hash, codec, is_lossless,
                    sample_rate_hz, bit_depth, bitrate_kbps, channels, has_cover_art,
                    rg_track_gain_db, rg_track_peak, rg_album_gain_db, rg_album_peak,
                    play_count, last_played_at, integrity_verified_at, added_at, updated_at
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                    ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27
                )
                ON CONFLICT(id) DO UPDATE SET
                    album_id = excluded.album_id,
                    disc_number = excluded.disc_number,
                    track_number = excluded.track_number,
                    title = excluded.title,
                    artist = excluded.artist,
                    duration_ms = excluded.duration_ms,
                    file_path = excluded.file_path,
                    file_size_bytes = excluded.file_size_bytes,
                    file_mtime_unix = excluded.file_mtime_unix,
                    xxh3_hash = excluded.xxh3_hash,
                    codec = excluded.codec,
                    is_lossless = excluded.is_lossless,
                    sample_rate_hz = excluded.sample_rate_hz,
                    bit_depth = excluded.bit_depth,
                    bitrate_kbps = excluded.bitrate_kbps,
                    channels = excluded.channels,
                    has_cover_art = excluded.has_cover_art,
                    rg_track_gain_db = excluded.rg_track_gain_db,
                    rg_track_peak = excluded.rg_track_peak,
                    rg_album_gain_db = excluded.rg_album_gain_db,
                    rg_album_peak = excluded.rg_album_peak,
                    integrity_verified_at = excluded.integrity_verified_at,
                    missing_at = NULL,
                    updated_at = excluded.updated_at
                WHERE tracks.album_id IS NOT excluded.album_id
                    OR tracks.disc_number IS NOT excluded.disc_number
                    OR tracks.track_number IS NOT excluded.track_number
                    OR tracks.title IS NOT excluded.title
                    OR tracks.artist IS NOT excluded.artist
                    OR tracks.duration_ms IS NOT excluded.duration_ms
                    OR tracks.file_path IS NOT excluded.file_path
                    OR tracks.file_size_bytes IS NOT excluded.file_size_bytes
                    OR tracks.file_mtime_unix IS NOT excluded.file_mtime_unix
                    OR tracks.xxh3_hash IS NOT excluded.xxh3_hash
                    OR tracks.codec IS NOT excluded.codec
                    OR tracks.is_lossless IS NOT excluded.is_lossless
                    OR tracks.sample_rate_hz IS NOT excluded.sample_rate_hz
                    OR tracks.bit_depth IS NOT excluded.bit_depth
                    OR tracks.bitrate_kbps IS NOT excluded.bitrate_kbps
                    OR tracks.channels IS NOT excluded.channels
                    OR tracks.has_cover_art IS NOT excluded.has_cover_art
                    OR tracks.rg_track_gain_db IS NOT excluded.rg_track_gain_db
                    OR tracks.rg_track_peak IS NOT excluded.rg_track_peak
                    OR tracks.rg_album_gain_db IS NOT excluded.rg_album_gain_db
                    OR tracks.rg_album_peak IS NOT excluded.rg_album_peak
                    OR tracks.integrity_verified_at IS NOT excluded.integrity_verified_at
                    OR tracks.missing_at IS NOT NULL
                ",
            )
            .bind(track.id.to_string())
            .bind(track.album_id.to_string())
            .bind(track.disc_number)
            .bind(track.track_number)
            .bind(&track.title)
            .bind(&track.artist)
            .bind(track.duration_ms)
            .bind(&track.file_path)
            .bind(track.file_size_bytes)
            .bind(track.file_mtime_unix)
            .bind(&track.xxh3_hash)
            .bind(&track.codec)
            .bind(i32::from(track.is_lossless))
            .bind(track.sample_rate_hz)
            .bind(track.bit_depth)
            .bind(track.bitrate_kbps)
            .bind(track.channels)
            .bind(i32::from(track.has_cover_art))
            .bind(track.rg_track_gain_db)
            .bind(track.rg_track_peak)
            .bind(track.rg_album_gain_db)
            .bind(track.rg_album_peak)
            .bind(track.play_count)
            .bind(track.last_played_at.map(fmt_dt))
            .bind(track.integrity_verified_at.map(fmt_dt))
            .bind(fmt_dt(track.added_at))
            .bind(fmt_dt(track.updated_at))
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }

        // Replace derived (genre/style) tags only when the set actually changed.
        // Custom/mood tags are preserved and unchanged re-scans avoid FTS churn.
        let existing_rows = sqlx::query(
            r"
            SELECT t.name AS name, t.kind AS kind
            FROM album_tags at
            JOIN tags t ON t.id = at.tag_id
            WHERE at.album_id = ?1 AND t.kind IN ('genre', 'style')
            ",
        )
        .bind(album.id.to_string())
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;

        let mut existing_pairs: Vec<(String, String)> = existing_rows
            .iter()
            .map(|row| {
                let name: String = row.try_get("name").map_err(db_err)?;
                let kind: String = row.try_get("kind").map_err(db_err)?;
                Ok((name.to_lowercase(), kind))
            })
            .collect::<CoreResult<Vec<_>>>()?;
        existing_pairs.sort();

        let mut desired_pairs: Vec<(String, String)> = tags
            .iter()
            .filter(|t| matches!(t.kind, TagKind::Genre | TagKind::Style))
            .map(|t| (t.name.to_lowercase(), t.kind.as_str().to_string()))
            .collect();
        desired_pairs.sort();
        desired_pairs.dedup();

        if existing_pairs != desired_pairs {
            sqlx::query(
                "DELETE FROM album_tags WHERE album_id = ?1 AND tag_id IN (SELECT id FROM tags WHERE kind IN ('genre', 'style'))",
            )
            .bind(album.id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }

        for tag in tags {
            sqlx::query("INSERT OR IGNORE INTO tags (name, kind) VALUES (?1, ?2)")
                .bind(&tag.name)
                .bind(tag.kind.as_str())
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;

            let tag_id: i64 =
                sqlx::query_scalar("SELECT id FROM tags WHERE name = ?1 AND kind = ?2")
                    .bind(&tag.name)
                    .bind(tag.kind.as_str())
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(db_err)?;

            sqlx::query("INSERT OR IGNORE INTO album_tags (album_id, tag_id) VALUES (?1, ?2)")
                .bind(album.id.to_string())
                .bind(tag_id)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }

        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn get_album(&self, album_id: Uuid) -> CoreResult<Option<AlbumWithTracks>> {
        let album_row = sqlx::query("SELECT * FROM albums WHERE id = ?1")
            .bind(album_id.to_string())
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;

        let Some(album_row) = album_row else {
            return Ok(None);
        };
        let album = row_to_album(&album_row)?;

        let track_rows = sqlx::query(
            "SELECT * FROM tracks WHERE album_id = ?1 ORDER BY disc_number ASC, track_number ASC",
        )
        .bind(album_id.to_string())
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;

        let tracks = track_rows
            .iter()
            .map(row_to_track)
            .collect::<CoreResult<Vec<_>>>()?;

        let tag_rows = sqlx::query(
            r"
            SELECT t.name, t.kind
            FROM tags t
            JOIN album_tags at ON at.tag_id = t.id
            WHERE at.album_id = ?1
            ORDER BY t.kind ASC, t.name ASC
            ",
        )
        .bind(album_id.to_string())
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;

        let mut tags = Vec::with_capacity(tag_rows.len());
        for r in tag_rows {
            let name: String = r.try_get("name").map_err(db_err)?;
            let kind_str: String = r.try_get("kind").map_err(db_err)?;
            let kind = TagKind::from_str_lossy(&kind_str).unwrap_or(TagKind::Custom);
            tags.push(Tag { name, kind });
        }

        Ok(Some(AlbumWithTracks {
            album,
            tracks,
            tags,
        }))
    }

    async fn delete_album(&self, album_id: Uuid) -> CoreResult<()> {
        sqlx::query("DELETE FROM albums WHERE id = ?1")
            .bind(album_id.to_string())
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn search_fts(&self, query: &str, limit: u32, offset: u32) -> CoreResult<Vec<SearchHit>> {
        let terms = parse_fts_terms(query);
        if terms.is_empty() {
            return Ok(Vec::new());
        }

        let rows = self.query_fts_rows(&terms.join(" "), limit, offset).await?;
        let rows = if rows.is_empty() && terms.len() > 1 {
            self.query_fts_rows(&terms.join(" OR "), limit, offset)
                .await?
        } else {
            rows
        };

        let mut hits = Vec::with_capacity(rows.len());
        for row in rows {
            let track_id_str: String = row.try_get("track_id").map_err(db_err)?;
            let album_id_str: String = row.try_get("album_id").map_err(db_err)?;
            let year_str: String = row.try_get("year").map_err(db_err)?;
            let year = year_str.parse::<i32>().ok();
            hits.push(SearchHit {
                track_id: parse_uuid(&track_id_str)?,
                album_id: parse_uuid(&album_id_str)?,
                artist: row.try_get("artist").map_err(db_err)?,
                album_artist: row.try_get("album_artist").map_err(db_err)?,
                album_title: row.try_get("album_title").map_err(db_err)?,
                track_title: row.try_get("track_title").map_err(db_err)?,
                tags_text: row.try_get("tags_text").map_err(db_err)?,
                year,
                format: row.try_get("format").map_err(db_err)?,
                rank: row.try_get("rank").map_err(db_err)?,
                snippet: row.try_get("snippet").map_err(db_err)?,
            });
        }

        Ok(hits)
    }

    async fn find_duplicates(
        &self,
        normalized_key: &str,
        discogs_master_id: Option<i64>,
    ) -> CoreResult<Vec<Album>> {
        let rows = if let Some(master_id) = discogs_master_id {
            sqlx::query("SELECT * FROM albums WHERE normalized_key = ?1 OR discogs_master_id = ?2")
                .bind(normalized_key)
                .bind(master_id)
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?
        } else {
            sqlx::query("SELECT * FROM albums WHERE normalized_key = ?1")
                .bind(normalized_key)
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?
        };

        rows.iter().map(row_to_album).collect()
    }

    async fn find_track_by_hash(&self, xxh3_hash: &str) -> CoreResult<Option<Track>> {
        let row = sqlx::query("SELECT * FROM tracks WHERE xxh3_hash = ?1 LIMIT 1")
            .bind(xxh3_hash)
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;

        row.as_ref().map(row_to_track).transpose()
    }

    async fn has_album_root(&self, root_path: &str) -> CoreResult<bool> {
        let exists = sqlx::query_scalar::<_, i64>(
            "SELECT EXISTS(SELECT 1 FROM albums WHERE root_path = ?1)",
        )
        .bind(root_path)
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        Ok(exists != 0)
    }

    async fn list_tracks_under_root(&self, root_path: &str) -> CoreResult<Vec<Track>> {
        let pattern = descendant_like_pattern(root_path);
        let rows = sqlx::query(
            r"
            SELECT t.* FROM tracks t
            JOIN albums a ON a.id = t.album_id
            WHERE a.root_path = ?1 OR a.root_path LIKE ?2 ESCAPE '\'
            ORDER BY a.root_path ASC, t.disc_number ASC, t.track_number ASC
            ",
        )
        .bind(root_path)
        .bind(pattern)
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        rows.iter().map(row_to_track).collect()
    }

    async fn list_albums_under_root(&self, root_path: &str) -> CoreResult<Vec<Album>> {
        let pattern = descendant_like_pattern(root_path);
        let rows = sqlx::query(
            r"
            SELECT a.* FROM albums a
            WHERE a.root_path = ?1 OR a.root_path LIKE ?2 ESCAPE '\'
            ORDER BY a.root_path ASC
            ",
        )
        .bind(root_path)
        .bind(pattern)
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        rows.iter().map(row_to_album).collect()
    }

    async fn list_album_tags_under_root(
        &self,
        root_path: &str,
    ) -> CoreResult<HashMap<Uuid, Vec<Tag>>> {
        let pattern = descendant_like_pattern(root_path);
        let rows = sqlx::query(
            r"
            SELECT a.id AS album_id, t.name AS name, t.kind AS kind
            FROM albums a
            JOIN album_tags at ON at.album_id = a.id
            JOIN tags t ON t.id = at.tag_id
            WHERE a.root_path = ?1 OR a.root_path LIKE ?2 ESCAPE '\'
            ORDER BY a.id ASC, t.kind ASC, t.name ASC
            ",
        )
        .bind(root_path)
        .bind(pattern)
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;

        let mut out: HashMap<Uuid, Vec<Tag>> = HashMap::new();
        for row in rows {
            let album_id_str: String = row.try_get("album_id").map_err(db_err)?;
            let name: String = row.try_get("name").map_err(db_err)?;
            let kind_str: String = row.try_get("kind").map_err(db_err)?;
            let kind = TagKind::from_str_lossy(&kind_str)
                .ok_or_else(|| CoreError::Database(format!("invalid tag kind: {kind_str}")))?;
            out.entry(parse_uuid(&album_id_str)?)
                .or_default()
                .push(Tag { name, kind });
        }
        Ok(out)
    }

    async fn mark_tracks_missing(&self, track_ids: &[Uuid]) -> CoreResult<usize> {
        if track_ids.is_empty() {
            return Ok(0);
        }
        let now = fmt_dt(Utc::now());
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        let mut updated: u64 = 0;
        for chunk in track_ids.chunks(200) {
            let placeholders = (0..chunk.len())
                .map(|i| format!("?{}", i + 2))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "UPDATE tracks SET missing_at = ?1, updated_at = ?1 WHERE missing_at IS NULL AND id IN ({placeholders})"
            );
            let mut query = sqlx::query(&sql).bind(&now);
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let res = query.execute(&mut *tx).await.map_err(db_err)?;
            updated += res.rows_affected();
        }
        tx.commit().await.map_err(db_err)?;
        Ok(usize::try_from(updated).unwrap_or(usize::MAX))
    }

    async fn delete_empty_albums_under_root(&self, root_path: &str) -> CoreResult<usize> {
        let pattern = descendant_like_pattern(root_path);
        let res = sqlx::query(
            r"
            DELETE FROM albums
            WHERE (root_path = ?1 OR root_path LIKE ?2 ESCAPE '\')
              AND NOT EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = albums.id)
            ",
        )
        .bind(root_path)
        .bind(pattern)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(usize::try_from(res.rows_affected()).unwrap_or(usize::MAX))
    }

    async fn begin_scan_run(
        &self,
        run_id: Uuid,
        root_path: &str,
        started_at: DateTime<Utc>,
    ) -> CoreResult<()> {
        sqlx::query(
            r"
            INSERT INTO scan_runs (id, root_path, started_at, status)
            VALUES (?1, ?2, ?3, 'running')
            ON CONFLICT(id) DO UPDATE SET
                root_path = excluded.root_path,
                started_at = excluded.started_at,
                status = excluded.status
            ",
        )
        .bind(run_id.to_string())
        .bind(root_path)
        .bind(fmt_dt(started_at))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn finish_scan_run(&self, run: &ScanRun) -> CoreResult<()> {
        sqlx::query(
            r"
            UPDATE scan_runs SET
                finished_at = ?2,
                status = ?3,
                scanned_files = ?4,
                unchanged_tracks = ?5,
                indexed_tracks = ?6,
                missing_tracks = ?7,
                error_message = ?8
            WHERE id = ?1
            ",
        )
        .bind(run.id.to_string())
        .bind(run.finished_at.map(fmt_dt))
        .bind(run.status.as_str())
        .bind(run.scanned_files)
        .bind(run.unchanged_tracks)
        .bind(run.indexed_tracks)
        .bind(run.missing_tracks)
        .bind(&run.error_message)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_scan_runs(
        &self,
        root_path: Option<&str>,
        limit: u32,
    ) -> CoreResult<Vec<ScanRun>> {
        let limit = i64::from(limit.min(500));
        let rows = if let Some(root) = root_path {
            sqlx::query(
                "SELECT * FROM scan_runs WHERE root_path = ?1 ORDER BY started_at DESC LIMIT ?2",
            )
            .bind(root)
            .bind(limit)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?
        } else {
            sqlx::query("SELECT * FROM scan_runs ORDER BY started_at DESC LIMIT ?1")
                .bind(limit)
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?
        };
        rows.iter().map(row_to_scan_run).collect()
    }

    async fn touch_library_root(
        &self,
        root_path: &str,
        scanned_at: DateTime<Utc>,
    ) -> CoreResult<()> {
        let stamp = fmt_dt(scanned_at);
        sqlx::query(
            r"
            INSERT INTO library_roots (root_path, label, scan_enabled, last_scanned_at, created_at, updated_at)
            VALUES (?1, NULL, 1, ?2, ?2, ?2)
            ON CONFLICT(root_path) DO UPDATE SET
                last_scanned_at = excluded.last_scanned_at,
                updated_at = excluded.updated_at
            ",
        )
        .bind(root_path)
        .bind(&stamp)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn upsert_library_root(&self, root: &LibraryRoot) -> CoreResult<()> {
        sqlx::query(
            r"
            INSERT INTO library_roots (root_path, label, scan_enabled, write_enabled, last_scanned_at, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(root_path) DO UPDATE SET
                label = excluded.label,
                scan_enabled = excluded.scan_enabled,
                last_scanned_at = COALESCE(excluded.last_scanned_at, library_roots.last_scanned_at),
                updated_at = excluded.updated_at
            ",
        )
        .bind(&root.root_path)
        .bind(&root.label)
        .bind(i32::from(root.scan_enabled))
        .bind(i32::from(root.write_enabled))
        .bind(root.last_scanned_at.map(fmt_dt))
        .bind(fmt_dt(root.created_at))
        .bind(fmt_dt(root.updated_at))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_library_roots(&self) -> CoreResult<Vec<LibraryRoot>> {
        let rows =
            sqlx::query("SELECT * FROM library_roots ORDER BY created_at ASC, root_path ASC")
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?;
        rows.iter().map(row_to_library_root).collect()
    }

    async fn set_library_root_write_enabled(
        &self,
        root_path: &str,
        enabled: bool,
    ) -> CoreResult<()> {
        let result = sqlx::query(
            r"
            UPDATE library_roots
            SET write_enabled = ?2,
                updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
            WHERE root_path = ?1
            ",
        )
        .bind(root_path)
        .bind(i32::from(enabled))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        if result.rows_affected() == 0 {
            return Err(CoreError::NotFound(format!(
                "library root not found: {root_path}"
            )));
        }
        Ok(())
    }

    async fn delete_library_root(&self, root_path: &str) -> CoreResult<()> {
        sqlx::query("DELETE FROM library_roots WHERE root_path = ?1")
            .bind(root_path)
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn record_play(&self, track_id: Uuid) -> CoreResult<()> {
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        let album_id_str: Option<String> =
            sqlx::query_scalar("SELECT album_id FROM tracks WHERE id = ?1")
                .bind(track_id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?;
        let Some(album_id_str) = album_id_str else {
            return Err(CoreError::NotFound(format!("track {track_id} not found")));
        };
        let now = fmt_dt(Utc::now());
        sqlx::query(
            "UPDATE tracks SET play_count = play_count + 1, last_played_at = ?1, updated_at = ?1 WHERE id = ?2",
        )
        .bind(&now)
        .bind(track_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        sqlx::query("INSERT INTO play_history (track_id, album_id, played_at) VALUES (?1, ?2, ?3)")
            .bind(track_id.to_string())
            .bind(&album_id_str)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn save_player_queue(&self, track_ids: &[Uuid], queue_index: usize) -> CoreResult<()> {
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        sqlx::query("DELETE FROM player_queue")
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        for (position, id) in track_ids.iter().enumerate() {
            sqlx::query("INSERT INTO player_queue (position, track_id) VALUES (?1, ?2)")
                .bind(i64::try_from(position).unwrap_or(0))
                .bind(id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
        let now = fmt_dt(Utc::now());
        sqlx::query(
            "INSERT INTO player_state (id, queue_index, updated_at) VALUES (1, ?1, ?2) \
             ON CONFLICT(id) DO UPDATE SET queue_index = excluded.queue_index, updated_at = excluded.updated_at",
        )
        .bind(i64::try_from(queue_index).unwrap_or(0))
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn save_queue_index(&self, queue_index: usize) -> CoreResult<()> {
        let now = fmt_dt(Utc::now());
        sqlx::query(
            "INSERT INTO player_state (id, queue_index, updated_at) VALUES (1, ?1, ?2) \
             ON CONFLICT(id) DO UPDATE SET queue_index = excluded.queue_index, updated_at = excluded.updated_at",
        )
        .bind(i64::try_from(queue_index).unwrap_or(0))
        .bind(&now)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn load_player_queue(&self) -> CoreResult<(Vec<Uuid>, usize)> {
        let rows = sqlx::query(
            "SELECT pq.track_id AS track_id FROM player_queue pq \
             JOIN tracks t ON t.id = pq.track_id \
             WHERE t.missing_at IS NULL ORDER BY pq.position ASC",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut ids = Vec::with_capacity(rows.len());
        for row in rows {
            let id: String = row.try_get("track_id").map_err(db_err)?;
            ids.push(parse_uuid(&id)?);
        }
        let index: Option<i64> =
            sqlx::query_scalar("SELECT queue_index FROM player_state WHERE id = 1")
                .fetch_optional(self.pool())
                .await
                .map_err(db_err)?;
        let index = usize::try_from(index.unwrap_or(0)).unwrap_or(0);
        Ok((ids, index))
    }

    async fn queued_playables(&self, track_ids: &[Uuid]) -> CoreResult<Vec<PlayableTrack>> {
        let items = self.list_tracks_by_ids(track_ids).await?;
        Ok(items.iter().map(TrackListItem::to_playable).collect())
    }

    async fn get_app_setting(&self, key: &str) -> CoreResult<Option<String>> {
        sqlx::query_scalar("SELECT value FROM app_settings WHERE key = ?1")
            .bind(key)
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)
    }

    async fn set_app_setting(&self, key: &str, value: &str) -> CoreResult<()> {
        let now = fmt_dt(Utc::now());
        sqlx::query(
            "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(&now)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn insert_mutation_plan(
        &self,
        plan: &MutationPlanRecord,
        files: &[MutationFileRecord],
    ) -> CoreResult<()> {
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO mutation_plans \
             (id, kind, status, description, payload_json, created_at, applied_at, undone_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(plan.id.to_string())
        .bind(&plan.kind)
        .bind(&plan.status)
        .bind(&plan.description)
        .bind(&plan.payload_json)
        .bind(fmt_dt(plan.created_at))
        .bind(plan.applied_at.map(fmt_dt))
        .bind(plan.undone_at.map(fmt_dt))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        for file in files {
            sqlx::query(
                "INSERT INTO mutation_files \
                 (plan_id, position, path, action, before_hash, before_size, before_mtime_ns, \
                  backup_path, after_path, after_hash, status) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )
            .bind(file.plan_id.to_string())
            .bind(file.position)
            .bind(&file.path)
            .bind(&file.action)
            .bind(&file.before_hash)
            .bind(file.before_size)
            .bind(file.before_mtime_ns)
            .bind(&file.backup_path)
            .bind(&file.after_path)
            .bind(&file.after_hash)
            .bind(&file.status)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn get_mutation_plan(
        &self,
        plan_id: Uuid,
    ) -> CoreResult<Option<(MutationPlanRecord, Vec<MutationFileRecord>)>> {
        let row = sqlx::query("SELECT * FROM mutation_plans WHERE id = ?1")
            .bind(plan_id.to_string())
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let plan = row_to_mutation_plan(&row)?;
        let file_rows =
            sqlx::query("SELECT * FROM mutation_files WHERE plan_id = ?1 ORDER BY position ASC")
                .bind(plan_id.to_string())
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?;
        let mut files = Vec::with_capacity(file_rows.len());
        for row in file_rows {
            files.push(row_to_mutation_file(&row)?);
        }
        Ok(Some((plan, files)))
    }

    async fn list_mutation_plans(&self, limit: u32) -> CoreResult<Vec<MutationPlanRecord>> {
        let rows =
            sqlx::query("SELECT * FROM mutation_plans ORDER BY created_at DESC, id ASC LIMIT ?1")
                .bind(i64::from(limit))
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(row_to_mutation_plan(&row)?);
        }
        Ok(out)
    }

    async fn list_mutation_plans_page(
        &self,
        filter: &MutationPlanFilter,
    ) -> CoreResult<Vec<MutationPlanSummary>> {
        let rows = sqlx::query(
            "SELECT p.id, p.kind, p.status, p.description, p.created_at, p.applied_at, \
             p.undone_at, COUNT(f.plan_id) AS file_count \
             FROM mutation_plans p LEFT JOIN mutation_files f ON f.plan_id = p.id \
             WHERE (?1 IS NULL OR p.kind = ?1) AND (?2 IS NULL OR p.status = ?2) \
             GROUP BY p.id ORDER BY p.created_at DESC, p.id ASC LIMIT ?3 OFFSET ?4",
        )
        .bind(filter.kind.as_deref())
        .bind(filter.status.as_deref())
        .bind(i64::from(filter.limit))
        .bind(i64::from(filter.offset))
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(row_to_mutation_plan_summary(&row)?);
        }
        Ok(out)
    }

    async fn count_mutation_plans(
        &self,
        kind: Option<&str>,
        status: Option<&str>,
    ) -> CoreResult<i64> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS n FROM mutation_plans p \
             WHERE (?1 IS NULL OR p.kind = ?1) AND (?2 IS NULL OR p.status = ?2)",
        )
        .bind(kind)
        .bind(status)
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        row.try_get("n").map_err(db_err)
    }

    async fn update_mutation_plan_status(&self, plan_id: Uuid, status: &str) -> CoreResult<()> {
        let now = fmt_dt(Utc::now());
        let res = sqlx::query(
            "UPDATE mutation_plans SET status = ?2, \
             applied_at = CASE WHEN ?2 = 'applied' THEN COALESCE(applied_at, ?3) ELSE applied_at END, \
             undone_at = CASE WHEN ?2 = 'undone' THEN COALESCE(undone_at, ?3) ELSE undone_at END \
             WHERE id = ?1",
        )
        .bind(plan_id.to_string())
        .bind(status)
        .bind(&now)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Err(CoreError::NotFound(format!(
                "mutation plan {plan_id} not found"
            )));
        }
        Ok(())
    }

    async fn save_mutation_file(&self, file: &MutationFileRecord) -> CoreResult<()> {
        let res = sqlx::query(
            "UPDATE mutation_files SET before_hash = ?3, before_size = ?4, before_mtime_ns = ?5, \
             backup_path = ?6, after_path = ?7, after_hash = ?8, status = ?9 \
             WHERE plan_id = ?1 AND position = ?2",
        )
        .bind(file.plan_id.to_string())
        .bind(file.position)
        .bind(&file.before_hash)
        .bind(file.before_size)
        .bind(file.before_mtime_ns)
        .bind(&file.backup_path)
        .bind(&file.after_path)
        .bind(&file.after_hash)
        .bind(&file.status)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Err(CoreError::NotFound(format!(
                "mutation file {}:{} not found",
                file.plan_id, file.position
            )));
        }
        Ok(())
    }
}
