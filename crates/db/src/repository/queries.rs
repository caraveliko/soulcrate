use crate::pool::SqliteDb;
use chrono::Utc;
use soulcrate_core::{
    Album, AlbumPage, AlbumQuery, ArtistPage, ArtistQuery, ArtistSortField, ArtistSummary,
    CoreResult, DashboardDecade, DashboardTopTrack, DuplicateAlbumGroup, FacetCount,
    FileHealthIssue, FormatCount, HealthAlbumRef, IncompleteAlbumInfo, LibraryDashboard,
    LibraryFacets, LibraryHealthReport, LossyDuplicateGroup, Tag, TagKind, TrackListItem,
    TrackPage, TrackQuery, YearCount,
};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

use super::helpers::{
    ALBUM_VISIBLE_SQL, SqlBind, album_order_sql, bind_all, build_album_filters,
    build_track_filters, db_err, fmt_dt, parse_opt_dt, parse_uuid, row_to_album,
    row_to_track_list_item, track_order_sql,
};

impl SqliteDb {
    pub async fn add_album_tag(&self, album_id: Uuid, tag: &Tag) -> CoreResult<()> {
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        sqlx::query("INSERT OR IGNORE INTO tags (name, kind) VALUES (?1, ?2)")
            .bind(&tag.name)
            .bind(tag.kind.as_str())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

        let tag_id: i64 = sqlx::query_scalar("SELECT id FROM tags WHERE name = ?1 AND kind = ?2")
            .bind(&tag.name)
            .bind(tag.kind.as_str())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;

        sqlx::query("INSERT OR IGNORE INTO album_tags (album_id, tag_id) VALUES (?1, ?2)")
            .bind(album_id.to_string())
            .bind(tag_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    pub async fn remove_album_tag(
        &self,
        album_id: Uuid,
        tag_name: &str,
        kind: TagKind,
    ) -> CoreResult<()> {
        sqlx::query(
            r"
            DELETE FROM album_tags
            WHERE album_id = ?1
              AND tag_id IN (SELECT id FROM tags WHERE name = ?2 AND kind = ?3)
            ",
        )
        .bind(album_id.to_string())
        .bind(tag_name)
        .bind(kind.as_str())
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub(super) async fn query_fts_rows(
        &self,
        fts_query: &str,
        limit: u32,
        offset: u32,
    ) -> CoreResult<Vec<SqliteRow>> {
        sqlx::query(
            r"
            SELECT track_id, album_id, artist, album_artist, album_title, track_title,
                   tags_text, year, format,
                   bm25(library_fts, 0.0, 0.0, 4.0, 5.0, 6.0, 8.0, 2.0, 0.5, 0.5) AS rank,
                   snippet(library_fts, -1, '⟪', '⟫', '…', 16) AS snippet
            FROM library_fts
            WHERE library_fts MATCH ?1
            ORDER BY rank ASC
            LIMIT ?2 OFFSET ?3
            ",
        )
        .bind(fts_query)
        .bind(i64::from(limit))
        .bind(i64::from(offset))
        .fetch_all(self.pool())
        .await
        .map_err(db_err)
    }

    pub async fn list_albums_page(&self, query: &AlbumQuery) -> CoreResult<AlbumPage> {
        let limit = query.limit.clamp(1, 500);
        let (where_sql, binds) = build_album_filters(query);

        let count_sql = format!("SELECT COUNT(*) AS cnt FROM albums a WHERE {where_sql}");
        let count_row = bind_all(sqlx::query(&count_sql), &binds)
            .fetch_one(self.pool())
            .await
            .map_err(db_err)?;
        let total: i64 = count_row.try_get("cnt").map_err(db_err)?;

        let order_sql = album_order_sql(query.sort, query.direction);
        let mut page_binds = binds;
        page_binds.push(SqlBind::Int(i64::from(limit)));
        let limit_ph = page_binds.len();
        page_binds.push(SqlBind::Int(i64::from(query.offset)));
        let offset_ph = page_binds.len();

        let sql = format!(
            "SELECT a.* FROM albums a WHERE {where_sql} ORDER BY {order_sql} LIMIT ?{limit_ph} OFFSET ?{offset_ph}"
        );
        let rows = bind_all(sqlx::query(&sql), &page_binds)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?;
        let items = rows
            .iter()
            .map(row_to_album)
            .collect::<CoreResult<Vec<_>>>()?;

        Ok(AlbumPage {
            items,
            total,
            limit,
            offset: query.offset,
        })
    }

    #[allow(clippy::too_many_lines)]
    pub async fn list_artists_page(&self, query: &ArtistQuery) -> CoreResult<ArtistPage> {
        let limit = query.limit.clamp(1, 500);
        let mut clauses = vec![
            ALBUM_VISIBLE_SQL.to_string(),
            "TRIM(a.album_artist) != ''".to_string(),
        ];
        let mut binds: Vec<SqlBind> = Vec::new();

        if let Some(search) = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            binds.push(SqlBind::Text(format!("%{search}%")));
            clauses.push(format!(
                "a.album_artist LIKE ?{} COLLATE NOCASE",
                binds.len()
            ));
        }
        if let Some(genre) = query
            .genre
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            binds.push(SqlBind::Text(genre.to_string()));
            clauses.push(format!(
                "EXISTS (SELECT 1 FROM album_tags at JOIN tags tg ON tg.id = at.tag_id \
                 WHERE at.album_id = a.id AND tg.name = ?{} COLLATE NOCASE \
                 AND tg.kind IN ('genre', 'style'))",
                binds.len()
            ));
        }

        let where_sql = clauses.join(" AND ");
        let count_sql = format!(
            "SELECT COUNT(DISTINCT a.album_artist COLLATE NOCASE) AS cnt FROM albums a WHERE {where_sql}"
        );
        let count_row = bind_all(sqlx::query(&count_sql), &binds)
            .fetch_one(self.pool())
            .await
            .map_err(db_err)?;
        let total: i64 = count_row.try_get("cnt").map_err(db_err)?;

        let dir = query.direction.as_sql();
        let order_sql = match query.sort {
            ArtistSortField::Name => format!("artist_name COLLATE NOCASE {dir}"),
            ArtistSortField::Albums => format!("album_count {dir}, artist_name COLLATE NOCASE ASC"),
            ArtistSortField::Tracks => format!("track_count {dir}, artist_name COLLATE NOCASE ASC"),
            ArtistSortField::Duration => {
                format!("total_duration_ms {dir}, artist_name COLLATE NOCASE ASC")
            }
        };

        let mut page_binds = binds;
        page_binds.push(SqlBind::Int(i64::from(limit)));
        let limit_ph = page_binds.len();
        page_binds.push(SqlBind::Int(i64::from(query.offset)));
        let offset_ph = page_binds.len();

        let sql = format!(
            "SELECT MIN(a.album_artist) AS artist_name, \
                    COUNT(*) AS album_count, \
                    COALESCE(SUM(a.total_tracks), 0) AS track_count, \
                    COALESCE(SUM(a.total_duration_ms), 0) AS total_duration_ms, \
                    MIN(a.year) AS first_year, \
                    MAX(a.year) AS last_year \
             FROM albums a \
             WHERE {where_sql} \
             GROUP BY a.album_artist COLLATE NOCASE \
             ORDER BY {order_sql} \
             LIMIT ?{limit_ph} OFFSET ?{offset_ph}"
        );
        let rows = bind_all(sqlx::query(&sql), &page_binds)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?;

        let mut items: Vec<ArtistSummary> = Vec::with_capacity(rows.len());
        let mut artist_names: Vec<String> = Vec::with_capacity(rows.len());
        for row in &rows {
            let name: String = row.try_get("artist_name").map_err(db_err)?;
            artist_names.push(name.to_lowercase());
            items.push(ArtistSummary {
                name,
                album_count: row.try_get("album_count").map_err(db_err)?,
                track_count: row.try_get("track_count").map_err(db_err)?,
                total_duration_ms: row.try_get("total_duration_ms").map_err(db_err)?,
                first_year: row.try_get("first_year").map_err(db_err)?,
                last_year: row.try_get("last_year").map_err(db_err)?,
                sample_album_ids: Vec::new(),
            });
        }

        if !items.is_empty() {
            let mut sample_map: HashMap<String, Vec<Uuid>> = HashMap::new();
            for chunk in artist_names.chunks(200) {
                let placeholders = (0..chunk.len())
                    .map(|i| format!("?{}", i + 1))
                    .collect::<Vec<_>>()
                    .join(", ");
                let sample_sql = format!(
                    "SELECT a.id AS id, LOWER(a.album_artist) AS artist_key \
                     FROM albums a \
                     WHERE {ALBUM_VISIBLE_SQL} AND LOWER(a.album_artist) IN ({placeholders}) \
                     ORDER BY a.cover_path IS NOT NULL DESC, a.year IS NULL ASC, a.year ASC, a.title COLLATE NOCASE ASC"
                );
                let mut q = sqlx::query(&sample_sql);
                for name in chunk {
                    q = q.bind(name);
                }
                let sample_rows = q.fetch_all(self.pool()).await.map_err(db_err)?;
                for row in sample_rows {
                    let key: String = row.try_get("artist_key").map_err(db_err)?;
                    let entry = sample_map.entry(key).or_default();
                    if entry.len() < 4 {
                        let id_str: String = row.try_get("id").map_err(db_err)?;
                        if let Ok(id) = parse_uuid(&id_str) {
                            entry.push(id);
                        }
                    }
                }
            }
            for item in &mut items {
                if let Some(ids) = sample_map.remove(&item.name.to_lowercase()) {
                    item.sample_album_ids = ids;
                }
            }
        }

        Ok(ArtistPage {
            items,
            total,
            limit,
            offset: query.offset,
        })
    }

    pub async fn list_tracks_page(&self, query: &TrackQuery) -> CoreResult<TrackPage> {
        let limit = query.limit.clamp(1, 500);
        let (where_sql, binds, has_search) = build_track_filters(query);
        let from_sql = if has_search {
            "FROM tracks t JOIN albums a ON a.id = t.album_id JOIN library_fts ON library_fts.track_id = t.id"
        } else {
            "FROM tracks t JOIN albums a ON a.id = t.album_id"
        };

        let count_sql = format!("SELECT COUNT(*) AS cnt {from_sql} WHERE {where_sql}");
        let count_row = bind_all(sqlx::query(&count_sql), &binds)
            .fetch_one(self.pool())
            .await
            .map_err(db_err)?;
        let total: i64 = count_row.try_get("cnt").map_err(db_err)?;

        let order_sql = track_order_sql(query.sort, query.direction, has_search);
        let snippet_expr = if has_search {
            "snippet(library_fts, -1, '⟪', '⟫', '…', 16) AS snippet"
        } else {
            "NULL AS snippet"
        };
        let mut page_binds = binds;
        page_binds.push(SqlBind::Int(i64::from(limit)));
        let limit_ph = page_binds.len();
        page_binds.push(SqlBind::Int(i64::from(query.offset)));
        let offset_ph = page_binds.len();

        let sql = format!(
            "SELECT t.*, a.title AS album_title, a.album_artist AS album_artist, \
                    a.year AS album_year, a.format AS album_format, \
                    a.is_lossless AS album_is_lossless, \
                    COALESCE((SELECT 1 FROM favorites f WHERE f.item_type = 'track' AND f.item_id = t.id), 0) AS is_favorite, \
                    (SELECT r.rating FROM ratings r WHERE r.item_type = 'track' AND r.item_id = t.id) AS rating, \
                    {snippet_expr} \
             {from_sql} WHERE {where_sql} \
             ORDER BY {order_sql} LIMIT ?{limit_ph} OFFSET ?{offset_ph}"
        );
        let rows = bind_all(sqlx::query(&sql), &page_binds)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?;
        let items = rows
            .iter()
            .map(row_to_track_list_item)
            .collect::<CoreResult<Vec<_>>>()?;

        Ok(TrackPage {
            items,
            total,
            limit,
            offset: query.offset,
        })
    }

    pub async fn list_tracks_by_ids(&self, ids: &[Uuid]) -> CoreResult<Vec<TrackListItem>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut found: HashMap<Uuid, TrackListItem> = HashMap::new();
        for chunk in ids.chunks(300) {
            let placeholders = (0..chunk.len())
                .map(|i| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT t.*, a.title AS album_title, a.album_artist AS album_artist, \
                        a.year AS album_year, a.format AS album_format, \
                        a.is_lossless AS album_is_lossless, \
                        COALESCE((SELECT 1 FROM favorites f WHERE f.item_type = 'track' AND f.item_id = t.id), 0) AS is_favorite, \
                        (SELECT r.rating FROM ratings r WHERE r.item_type = 'track' AND r.item_id = t.id) AS rating, \
                        NULL AS snippet \
                 FROM tracks t JOIN albums a ON a.id = t.album_id \
                 WHERE t.missing_at IS NULL AND t.id IN ({placeholders})"
            );
            let mut q = sqlx::query(&sql);
            for id in chunk {
                q = q.bind(id.to_string());
            }
            let rows = q.fetch_all(self.pool()).await.map_err(db_err)?;
            for row in &rows {
                let item = row_to_track_list_item(row)?;
                found.insert(item.id, item);
            }
        }
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(item) = found.remove(id) {
                out.push(item);
            }
        }
        Ok(out)
    }

    pub async fn list_facets(&self) -> CoreResult<LibraryFacets> {
        let genres = self
            .list_genres()
            .await?
            .into_iter()
            .map(|(name, count)| FacetCount { name, count })
            .collect();

        let year_rows = sqlx::query(&format!(
            "SELECT a.year AS year, COUNT(*) AS cnt FROM albums a \
             WHERE a.year IS NOT NULL AND {ALBUM_VISIBLE_SQL} \
             GROUP BY a.year ORDER BY a.year DESC"
        ))
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut years = Vec::with_capacity(year_rows.len());
        for row in year_rows {
            years.push(YearCount {
                year: row.try_get("year").map_err(db_err)?,
                count: row.try_get("cnt").map_err(db_err)?,
            });
        }

        let format_rows = sqlx::query(&format!(
            "SELECT a.format AS format, a.is_lossless AS is_lossless, COUNT(*) AS cnt \
             FROM albums a WHERE {ALBUM_VISIBLE_SQL} \
             GROUP BY a.format, a.is_lossless ORDER BY cnt DESC, a.format COLLATE NOCASE ASC"
        ))
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut formats = Vec::with_capacity(format_rows.len());
        for row in format_rows {
            let is_lossless: i64 = row.try_get("is_lossless").map_err(db_err)?;
            formats.push(FormatCount {
                format: row.try_get("format").map_err(db_err)?,
                is_lossless: is_lossless != 0,
                count: row.try_get("cnt").map_err(db_err)?,
            });
        }

        Ok(LibraryFacets {
            genres,
            years,
            formats,
        })
    }

    fn health_ref(album: &Album) -> HealthAlbumRef {
        HealthAlbumRef {
            id: album.id,
            album_artist: album.album_artist.clone(),
            title: album.title.clone(),
            year: album.year,
            format: album.format.clone(),
            is_lossless: album.is_lossless,
            total_tracks: album.total_tracks,
            root_path: album.root_path.clone(),
            cover_path: album.cover_path.clone(),
            discogs_release_id: album.discogs_release_id,
        }
    }

    #[allow(clippy::too_many_lines)]
    pub async fn library_health_report(&self) -> CoreResult<LibraryHealthReport> {
        let album_rows = sqlx::query(&format!(
            "SELECT a.* FROM albums a WHERE {ALBUM_VISIBLE_SQL} \
             ORDER BY a.album_artist COLLATE NOCASE ASC, a.title COLLATE NOCASE ASC"
        ))
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let albums: Vec<Album> = album_rows
            .iter()
            .map(row_to_album)
            .collect::<CoreResult<_>>()?;

        let genre_rows = sqlx::query(
            "SELECT DISTINCT at.album_id AS album_id FROM album_tags at \
             JOIN tags t ON t.id = at.tag_id WHERE t.kind = 'genre'",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut albums_with_genre: HashSet<Uuid> = HashSet::new();
        for row in genre_rows {
            let id: String = row.try_get("album_id").map_err(db_err)?;
            albums_with_genre.insert(parse_uuid(&id)?);
        }

        let cover_rows = sqlx::query(
            "SELECT DISTINCT album_id FROM tracks WHERE missing_at IS NULL AND has_cover_art = 1",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut albums_with_embedded_cover: HashSet<Uuid> = HashSet::new();
        for row in cover_rows {
            let id: String = row.try_get("album_id").map_err(db_err)?;
            albums_with_embedded_cover.insert(parse_uuid(&id)?);
        }

        let total_tracks: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM tracks t JOIN albums a ON a.id = t.album_id WHERE t.missing_at IS NULL",
        )
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        let total_missing_tracks: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE missing_at IS NOT NULL")
                .fetch_one(self.pool())
                .await
                .map_err(db_err)?;

        let missing_rows = sqlx::query(
            r"
            SELECT t.id AS track_id, t.album_id AS album_id, t.title AS title, t.artist AS artist,
                   a.title AS album_title, a.album_artist AS album_artist, a.format AS format,
                   a.is_lossless AS is_lossless, t.file_path AS file_path,
                   t.missing_at AS missing_at
            FROM tracks t
            JOIN albums a ON a.id = t.album_id
            WHERE t.missing_at IS NOT NULL
            ORDER BY a.album_artist COLLATE NOCASE ASC, a.title COLLATE NOCASE ASC,
                     t.disc_number ASC, t.track_number ASC
            LIMIT 500
            ",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut missing_tracks = Vec::with_capacity(missing_rows.len());
        for row in missing_rows {
            let track_id: String = row.try_get("track_id").map_err(db_err)?;
            let album_id: String = row.try_get("album_id").map_err(db_err)?;
            let is_lossless: i64 = row.try_get("is_lossless").map_err(db_err)?;
            let missing_at: Option<String> = row.try_get("missing_at").map_err(db_err)?;
            missing_tracks.push(FileHealthIssue {
                track_id: parse_uuid(&track_id)?,
                album_id: parse_uuid(&album_id)?,
                title: row.try_get("title").map_err(db_err)?,
                artist: row.try_get("artist").map_err(db_err)?,
                album_title: row.try_get("album_title").map_err(db_err)?,
                album_artist: row.try_get("album_artist").map_err(db_err)?,
                format: row.try_get("format").map_err(db_err)?,
                is_lossless: is_lossless != 0,
                file_path: row.try_get("file_path").map_err(db_err)?,
                missing_at: parse_opt_dt(missing_at)?,
            });
        }

        let mut by_key: BTreeMap<String, Vec<&Album>> = BTreeMap::new();
        for album in &albums {
            by_key
                .entry(album.normalized_key.clone())
                .or_default()
                .push(album);
        }

        let mut duplicate_albums: Vec<DuplicateAlbumGroup> = Vec::new();
        let mut lossy_upgrades: Vec<LossyDuplicateGroup> = Vec::new();
        let mut reported_signatures: HashSet<Vec<Uuid>> = HashSet::new();

        for (key, group) in &by_key {
            if group.len() < 2 {
                continue;
            }
            duplicate_albums.push(DuplicateAlbumGroup {
                normalized_key: key.clone(),
                albums: group.iter().map(|a| Self::health_ref(a)).collect(),
            });
            let lossless: Vec<HealthAlbumRef> = group
                .iter()
                .filter(|a| a.is_lossless)
                .map(|a| Self::health_ref(a))
                .collect();
            let lossy: Vec<HealthAlbumRef> = group
                .iter()
                .filter(|a| !a.is_lossless)
                .map(|a| Self::health_ref(a))
                .collect();
            if !lossless.is_empty() && !lossy.is_empty() {
                let mut signature: Vec<Uuid> = group.iter().map(|a| a.id).collect();
                signature.sort();
                if reported_signatures.insert(signature) {
                    lossy_upgrades.push(LossyDuplicateGroup {
                        key: key.clone(),
                        lossless,
                        lossy,
                    });
                }
            }
        }

        let mut by_master: BTreeMap<i64, Vec<&Album>> = BTreeMap::new();
        for album in &albums {
            if let Some(master_id) = album.discogs_master_id {
                by_master.entry(master_id).or_default().push(album);
            }
        }
        for (master_id, group) in &by_master {
            if group.len() < 2 {
                continue;
            }
            let lossless: Vec<HealthAlbumRef> = group
                .iter()
                .filter(|a| a.is_lossless)
                .map(|a| Self::health_ref(a))
                .collect();
            let lossy: Vec<HealthAlbumRef> = group
                .iter()
                .filter(|a| !a.is_lossless)
                .map(|a| Self::health_ref(a))
                .collect();
            if !lossless.is_empty() && !lossy.is_empty() {
                let mut signature: Vec<Uuid> = group.iter().map(|a| a.id).collect();
                signature.sort();
                if reported_signatures.insert(signature) {
                    lossy_upgrades.push(LossyDuplicateGroup {
                        key: format!("discogs_master:{master_id}"),
                        lossless,
                        lossy,
                    });
                }
            }
        }

        let mut incomplete_albums: Vec<IncompleteAlbumInfo> = Vec::new();
        for album in &albums {
            let mut issues: Vec<String> = Vec::new();
            if album.year.is_none() {
                issues.push("missing_year".to_string());
            }
            if !albums_with_genre.contains(&album.id) {
                issues.push("missing_genre".to_string());
            }
            let has_cover_path = album
                .cover_path
                .as_deref()
                .is_some_and(|p| !p.trim().is_empty());
            if !has_cover_path && !albums_with_embedded_cover.contains(&album.id) {
                issues.push("missing_cover".to_string());
            }
            if album.discogs_release_id.is_none() {
                issues.push("missing_discogs".to_string());
            }
            if !issues.is_empty() {
                incomplete_albums.push(IncompleteAlbumInfo {
                    album: Self::health_ref(album),
                    issues,
                });
            }
        }

        let total_duplicate_groups = i64::try_from(duplicate_albums.len()).unwrap_or(0);
        let total_lossy_upgrade_groups = i64::try_from(lossy_upgrades.len()).unwrap_or(0);
        let total_incomplete_albums = i64::try_from(incomplete_albums.len()).unwrap_or(0);
        duplicate_albums.truncate(300);
        lossy_upgrades.truncate(300);
        incomplete_albums.truncate(300);

        Ok(LibraryHealthReport {
            total_albums: i64::try_from(albums.len()).unwrap_or(0),
            total_tracks,
            total_missing_tracks,
            total_duplicate_groups,
            total_lossy_upgrade_groups,
            total_incomplete_albums,
            missing_tracks,
            duplicate_albums,
            lossy_upgrades,
            incomplete_albums,
        })
    }

    pub async fn list_autotag_candidate_ids(&self, limit: u32) -> CoreResult<Vec<Uuid>> {
        let limit = i64::from(limit.clamp(1, 100));
        let rows = sqlx::query(&format!(
            "SELECT a.id AS id FROM albums a \
             WHERE {ALBUM_VISIBLE_SQL} \
               AND (a.discogs_release_id IS NULL \
                    OR a.year IS NULL \
                    OR NOT EXISTS (SELECT 1 FROM album_tags at JOIN tags t ON t.id = at.tag_id \
                                   WHERE at.album_id = a.id AND t.kind = 'genre')) \
             ORDER BY a.album_artist COLLATE NOCASE ASC, a.title COLLATE NOCASE ASC \
             LIMIT ?1"
        ))
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut ids = Vec::with_capacity(rows.len());
        for row in rows {
            let id: String = row.try_get("id").map_err(db_err)?;
            ids.push(parse_uuid(&id)?);
        }
        Ok(ids)
    }

    pub async fn list_albums(
        &self,
        genre: Option<&str>,
        artist: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> CoreResult<Vec<Album>> {
        let g = genre.map(str::trim).filter(|s| !s.is_empty());
        let a = artist.map(str::trim).filter(|s| !s.is_empty());

        let rows = match (g, a) {
            (Some(gv), Some(av)) => {
                sqlx::query(
                    r"
                    SELECT DISTINCT a.* FROM albums a
                    JOIN album_tags at ON at.album_id = a.id
                    JOIN tags t ON t.id = at.tag_id
                    WHERE t.name = ?1 COLLATE NOCASE AND a.album_artist = ?2 COLLATE NOCASE
                      AND (NOT EXISTS (SELECT 1 FROM tracks mt WHERE mt.album_id = a.id)
                           OR EXISTS (SELECT 1 FROM tracks t2 WHERE t2.album_id = a.id AND t2.missing_at IS NULL))
                    ORDER BY a.added_at DESC, a.album_artist COLLATE NOCASE ASC, a.year ASC
                    LIMIT ?3 OFFSET ?4
                    ",
                )
                .bind(gv)
                .bind(av)
                .bind(i64::from(limit))
                .bind(i64::from(offset))
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?
            }
            (Some(gv), None) => {
                sqlx::query(
                    r"
                    SELECT DISTINCT a.* FROM albums a
                    JOIN album_tags at ON at.album_id = a.id
                    JOIN tags t ON t.id = at.tag_id
                    WHERE t.name = ?1 COLLATE NOCASE
                      AND (NOT EXISTS (SELECT 1 FROM tracks mt WHERE mt.album_id = a.id)
                           OR EXISTS (SELECT 1 FROM tracks t2 WHERE t2.album_id = a.id AND t2.missing_at IS NULL))
                    ORDER BY a.added_at DESC, a.album_artist COLLATE NOCASE ASC, a.year ASC
                    LIMIT ?2 OFFSET ?3
                    ",
                )
                .bind(gv)
                .bind(i64::from(limit))
                .bind(i64::from(offset))
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?
            }
            (None, Some(av)) => {
                sqlx::query(
                    r"
                    SELECT a.* FROM albums a
                    WHERE a.album_artist = ?1 COLLATE NOCASE
                      AND (NOT EXISTS (SELECT 1 FROM tracks mt WHERE mt.album_id = a.id)
                           OR EXISTS (SELECT 1 FROM tracks t2 WHERE t2.album_id = a.id AND t2.missing_at IS NULL))
                    ORDER BY a.added_at DESC, a.album_artist COLLATE NOCASE ASC, a.year ASC
                    LIMIT ?2 OFFSET ?3
                    ",
                )
                .bind(av)
                .bind(i64::from(limit))
                .bind(i64::from(offset))
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?
            }
            (None, None) => {
                sqlx::query(
                    r"
                    SELECT a.* FROM albums a
                    WHERE (NOT EXISTS (SELECT 1 FROM tracks mt WHERE mt.album_id = a.id)
                           OR EXISTS (SELECT 1 FROM tracks t2 WHERE t2.album_id = a.id AND t2.missing_at IS NULL))
                    ORDER BY a.added_at DESC, a.album_artist COLLATE NOCASE ASC, a.year ASC
                    LIMIT ?1 OFFSET ?2
                    ",
                )
                .bind(i64::from(limit))
                .bind(i64::from(offset))
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?
            }
        };

        rows.iter().map(row_to_album).collect()
    }

    pub async fn list_genres(&self) -> CoreResult<Vec<(String, i64)>> {
        let rows = sqlx::query(
            r"
            SELECT t.name AS name, COUNT(at.album_id) AS cnt
            FROM tags t
            JOIN album_tags at ON at.tag_id = t.id
            WHERE t.kind = 'genre'
            GROUP BY t.id
            ORDER BY cnt DESC, t.name COLLATE NOCASE ASC
            ",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let name: String = row.try_get("name").map_err(db_err)?;
            let cnt: i64 = row.try_get("cnt").map_err(db_err)?;
            out.push((name, cnt));
        }
        Ok(out)
    }

    #[allow(clippy::too_many_lines)]
    pub async fn library_dashboard(&self) -> CoreResult<LibraryDashboard> {
        let total_albums: i64 = sqlx::query_scalar(&format!(
            "SELECT COUNT(*) FROM albums a WHERE {ALBUM_VISIBLE_SQL}"
        ))
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        let total_tracks: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE missing_at IS NULL")
                .fetch_one(self.pool())
                .await
                .map_err(db_err)?;
        let total_duration_ms: i64 = sqlx::query_scalar(&format!(
            "SELECT COALESCE(SUM(a.total_duration_ms), 0) FROM albums a WHERE {ALBUM_VISIBLE_SQL}"
        ))
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        let lossless_albums: i64 = sqlx::query_scalar(&format!(
            "SELECT COUNT(*) FROM albums a WHERE a.is_lossless = 1 AND {ALBUM_VISIBLE_SQL}"
        ))
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        let total_plays: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(play_count), 0) FROM tracks WHERE missing_at IS NULL",
        )
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;
        let threshold = fmt_dt(Utc::now() - chrono::Duration::days(30));
        let added_last_30_days: i64 = sqlx::query_scalar(&format!(
            "SELECT COUNT(*) FROM albums a WHERE a.added_at >= ?1 AND {ALBUM_VISIBLE_SQL}"
        ))
        .bind(&threshold)
        .fetch_one(self.pool())
        .await
        .map_err(db_err)?;

        let recent_rows = sqlx::query(&format!(
            "SELECT a.* FROM albums a WHERE {ALBUM_VISIBLE_SQL} \
             ORDER BY a.added_at DESC, a.album_artist COLLATE NOCASE ASC LIMIT 10"
        ))
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let recently_added = recent_rows
            .iter()
            .map(row_to_album)
            .collect::<CoreResult<Vec<_>>>()?;

        let top_rows = sqlx::query(
            r"
            SELECT t.id AS track_id, t.title AS title, t.artist AS artist,
                   a.title AS album_title, t.play_count AS play_count,
                   t.last_played_at AS last_played_at, t.duration_ms AS duration_ms,
                   a.format AS format, a.is_lossless AS is_lossless
            FROM tracks t
            JOIN albums a ON a.id = t.album_id
            WHERE t.missing_at IS NULL AND t.play_count > 0
            ORDER BY t.play_count DESC, t.last_played_at DESC, t.title COLLATE NOCASE ASC
            LIMIT 10
            ",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut top_played = Vec::with_capacity(top_rows.len());
        for row in top_rows {
            let track_id_str: String = row.try_get("track_id").map_err(db_err)?;
            let last_played: Option<String> = row.try_get("last_played_at").map_err(db_err)?;
            let is_lossless: i64 = row.try_get("is_lossless").map_err(db_err)?;
            top_played.push(DashboardTopTrack {
                track_id: parse_uuid(&track_id_str)?,
                title: row.try_get("title").map_err(db_err)?,
                artist: row.try_get("artist").map_err(db_err)?,
                album_title: row.try_get("album_title").map_err(db_err)?,
                play_count: row.try_get("play_count").map_err(db_err)?,
                last_played_at: parse_opt_dt(last_played)?,
                duration_ms: row.try_get("duration_ms").map_err(db_err)?,
                format: row.try_get("format").map_err(db_err)?,
                is_lossless: is_lossless != 0,
            });
        }

        let decade_rows = sqlx::query(&format!(
            "SELECT (a.year / 10) * 10 AS decade, COUNT(*) AS cnt FROM albums a \
             WHERE a.year IS NOT NULL AND {ALBUM_VISIBLE_SQL} \
             GROUP BY decade ORDER BY decade DESC"
        ))
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut decades = Vec::with_capacity(decade_rows.len());
        for row in decade_rows {
            decades.push(DashboardDecade {
                decade: row.try_get("decade").map_err(db_err)?,
                albums: row.try_get("cnt").map_err(db_err)?,
            });
        }

        Ok(LibraryDashboard {
            total_albums,
            total_tracks,
            total_duration_ms,
            lossless_albums,
            lossy_albums: total_albums - lossless_albums,
            total_plays,
            added_last_30_days,
            recently_added,
            top_played,
            decades,
        })
    }
}
