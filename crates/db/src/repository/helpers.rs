use chrono::{DateTime, SecondsFormat, Utc};
use soulcrate_core::{
    Album, AlbumQuery, AlbumSortField, CoreError, CoreResult, LibraryRoot, MutationFileRecord,
    MutationPlanRecord, MutationPlanSummary, ScanRun, ScanRunStatus, SortDirection, Track,
    TrackListItem, TrackQuery, TrackSortField,
};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

/// Escapes SQL `LIKE` wildcards so literal paths can be used as prefixes.
pub(super) fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    for ch in input.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// `LIKE` pattern matching every descendant root of a canonical root path.
pub(super) fn descendant_like_pattern(root: &str) -> String {
    format!("{}/%", escape_like(root))
}

/// Values bound into dynamically assembled `WHERE` clauses, in placeholder order.
#[derive(Debug, Clone)]
pub(super) enum SqlBind {
    Text(String),
    Int(i64),
}

pub(super) fn bind_all<'q>(
    mut query: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>>,
    binds: &'q [SqlBind],
) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>> {
    for bind in binds {
        query = match bind {
            SqlBind::Text(value) => query.bind(value.as_str()),
            SqlBind::Int(value) => query.bind(*value),
        };
    }
    query
}

/// SQL predicate that hides albums whose tracks are all missing (keeps zero-track albums).
pub(super) const ALBUM_VISIBLE_SQL: &str = "(NOT EXISTS (SELECT 1 FROM tracks mt WHERE mt.album_id = a.id) \
     OR EXISTS (SELECT 1 FROM tracks t2 WHERE t2.album_id = a.id AND t2.missing_at IS NULL))";

pub(super) fn push_text(
    clauses: &mut Vec<String>,
    binds: &mut Vec<SqlBind>,
    value: &str,
    fmt: fn(&str) -> String,
) {
    binds.push(SqlBind::Text(value.to_string()));
    let ph = format!("?{}", binds.len());
    clauses.push(fmt(&ph));
}

pub(super) fn push_int(
    clauses: &mut Vec<String>,
    binds: &mut Vec<SqlBind>,
    value: i64,
    fmt: fn(&str) -> String,
) {
    binds.push(SqlBind::Int(value));
    let ph = format!("?{}", binds.len());
    clauses.push(fmt(&ph));
}

pub(super) fn build_album_filters(query: &AlbumQuery) -> (String, Vec<SqlBind>) {
    let mut clauses = vec![ALBUM_VISIBLE_SQL.to_string()];
    let mut binds: Vec<SqlBind> = Vec::new();

    if let Some(artist) = query
        .artist
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        push_text(&mut clauses, &mut binds, artist, |ph| {
            format!("a.album_artist = {ph} COLLATE NOCASE")
        });
    }
    if let Some(genre) = query
        .genre
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        push_text(&mut clauses, &mut binds, genre, |ph| {
            format!(
                "EXISTS (SELECT 1 FROM album_tags at JOIN tags tg ON tg.id = at.tag_id \
                 WHERE at.album_id = a.id AND tg.name = {ph} COLLATE NOCASE \
                 AND tg.kind IN ('genre', 'style'))"
            )
        });
    }
    if let Some(year_min) = query.year_min {
        push_int(&mut clauses, &mut binds, i64::from(year_min), |ph| {
            format!("a.year IS NOT NULL AND a.year >= {ph}")
        });
    }
    if let Some(year_max) = query.year_max {
        push_int(&mut clauses, &mut binds, i64::from(year_max), |ph| {
            format!("a.year IS NOT NULL AND a.year <= {ph}")
        });
    }
    if let Some(format) = query
        .format
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        push_text(
            &mut clauses,
            &mut binds,
            &format.to_ascii_uppercase(),
            |ph| format!("UPPER(a.format) = {ph}"),
        );
    }
    if let Some(lossless) = query.lossless {
        push_int(&mut clauses, &mut binds, i64::from(lossless), |ph| {
            format!("a.is_lossless = {ph}")
        });
    }
    if query.favorites_only {
        clauses.push(
            "EXISTS (SELECT 1 FROM favorites f WHERE (f.item_type = 'album' AND f.item_id = a.id) \
             OR (f.item_type = 'track' AND f.item_id IN (SELECT ft.id FROM tracks ft WHERE ft.album_id = a.id)))"
                .to_string(),
        );
    }
    (clauses.join(" AND "), binds)
}

pub(super) fn album_order_sql(sort: AlbumSortField, direction: SortDirection) -> String {
    let d = direction.as_sql();
    let base = match sort {
        AlbumSortField::Artist => format!(
            "a.album_artist COLLATE NOCASE {d}, a.year IS NULL ASC, a.year ASC, a.title COLLATE NOCASE ASC"
        ),
        AlbumSortField::Title => {
            format!("a.title COLLATE NOCASE {d}, a.album_artist COLLATE NOCASE ASC")
        }
        AlbumSortField::Year => format!(
            "a.year IS NULL ASC, a.year {d}, a.album_artist COLLATE NOCASE ASC, a.title COLLATE NOCASE ASC"
        ),
        AlbumSortField::AddedAt => {
            format!("a.added_at {d}, a.album_artist COLLATE NOCASE ASC, a.title COLLATE NOCASE ASC")
        }
        AlbumSortField::Tracks => format!(
            "a.total_tracks {d}, a.album_artist COLLATE NOCASE ASC, a.title COLLATE NOCASE ASC"
        ),
        AlbumSortField::Duration => format!(
            "a.total_duration_ms {d}, a.album_artist COLLATE NOCASE ASC, a.title COLLATE NOCASE ASC"
        ),
    };
    format!("{base}, a.id ASC")
}

#[allow(clippy::needless_pass_by_value)]
pub(super) fn db_err(e: sqlx::Error) -> CoreError {
    CoreError::Database(e.to_string())
}

pub(super) fn fmt_dt(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(super) fn parse_dt(raw: &str) -> CoreResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| CoreError::Database(format!("invalid timestamp '{raw}': {e}")))
}

pub(super) fn parse_opt_dt(raw: Option<String>) -> CoreResult<Option<DateTime<Utc>>> {
    raw.map(|s| parse_dt(&s)).transpose()
}

pub(super) fn parse_uuid(raw: &str) -> CoreResult<Uuid> {
    Uuid::parse_str(raw).map_err(|e| CoreError::Database(format!("invalid uuid '{raw}': {e}")))
}

pub(super) fn build_track_filters(query: &TrackQuery) -> (String, Vec<SqlBind>, bool) {
    let mut clauses = vec!["t.missing_at IS NULL".to_string()];
    let mut binds: Vec<SqlBind> = Vec::new();

    let search_terms = query
        .search
        .as_deref()
        .map(parse_fts_terms)
        .unwrap_or_default();
    let has_search = !search_terms.is_empty();
    if has_search {
        binds.push(SqlBind::Text(search_terms.join(" ")));
        clauses.push(format!("library_fts MATCH ?{}", binds.len()));
    }
    if let Some(artist) = query
        .artist
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        push_text(&mut clauses, &mut binds, artist, |ph| {
            format!("a.album_artist = {ph} COLLATE NOCASE")
        });
    }
    if let Some(genre) = query
        .genre
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        push_text(&mut clauses, &mut binds, genre, |ph| {
            format!(
                "EXISTS (SELECT 1 FROM album_tags at JOIN tags tg ON tg.id = at.tag_id \
                 WHERE at.album_id = a.id AND tg.name = {ph} COLLATE NOCASE \
                 AND tg.kind IN ('genre', 'style'))"
            )
        });
    }
    if let Some(album_id) = query.album_id {
        push_text(&mut clauses, &mut binds, &album_id.to_string(), |ph| {
            format!("t.album_id = {ph}")
        });
    }
    if let Some(year_min) = query.year_min {
        push_int(&mut clauses, &mut binds, i64::from(year_min), |ph| {
            format!("a.year IS NOT NULL AND a.year >= {ph}")
        });
    }
    if let Some(year_max) = query.year_max {
        push_int(&mut clauses, &mut binds, i64::from(year_max), |ph| {
            format!("a.year IS NOT NULL AND a.year <= {ph}")
        });
    }
    if let Some(format) = query
        .format
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        push_text(
            &mut clauses,
            &mut binds,
            &format.to_ascii_uppercase(),
            |ph| format!("UPPER(a.format) = {ph}"),
        );
    }
    if let Some(lossless) = query.lossless {
        push_int(&mut clauses, &mut binds, i64::from(lossless), |ph| {
            format!("a.is_lossless = {ph}")
        });
    }
    if query.favorites_only {
        clauses.push(
            "EXISTS (SELECT 1 FROM favorites f WHERE f.item_type = 'track' AND f.item_id = t.id)"
                .to_string(),
        );
    }
    if let Some(min_rating) = query.min_rating {
        push_int(&mut clauses, &mut binds, i64::from(min_rating), |ph| {
            format!(
                "(SELECT r.rating FROM ratings r WHERE r.item_type = 'track' AND r.item_id = t.id) >= {ph}"
            )
        });
    }
    (clauses.join(" AND "), binds, has_search)
}

pub(super) fn track_order_sql(
    sort: TrackSortField,
    direction: SortDirection,
    has_search: bool,
) -> String {
    let d = direction.as_sql();
    let base = match sort {
        TrackSortField::Title => {
            format!("t.title COLLATE NOCASE {d}, t.artist COLLATE NOCASE ASC")
        }
        TrackSortField::Artist => format!(
            "t.artist COLLATE NOCASE {d}, a.title COLLATE NOCASE ASC, t.disc_number ASC, t.track_number ASC"
        ),
        TrackSortField::Album => format!(
            "a.album_artist COLLATE NOCASE {d}, a.title COLLATE NOCASE {d}, t.disc_number ASC, t.track_number ASC"
        ),
        TrackSortField::Year => format!(
            "a.year IS NULL ASC, a.year {d}, a.album_artist COLLATE NOCASE ASC, t.disc_number ASC, t.track_number ASC"
        ),
        TrackSortField::AddedAt => {
            format!("t.added_at {d}, t.artist COLLATE NOCASE ASC, t.title COLLATE NOCASE ASC")
        }
        TrackSortField::Duration => {
            format!("t.duration_ms {d}, t.artist COLLATE NOCASE ASC")
        }
        TrackSortField::PlayCount => {
            format!("t.play_count {d}, t.last_played_at DESC, t.title COLLATE NOCASE ASC")
        }
        TrackSortField::Relevance => {
            if has_search {
                "bm25(library_fts) ASC".to_string()
            } else {
                "t.title COLLATE NOCASE ASC".to_string()
            }
        }
    };
    format!("{base}, t.id ASC")
}

pub(super) fn row_to_track_list_item(row: &SqliteRow) -> CoreResult<TrackListItem> {
    let track = row_to_track(row)?;
    let year: Option<i32> = row.try_get("album_year").map_err(db_err)?;
    let album_title: String = row.try_get("album_title").map_err(db_err)?;
    let album_artist: String = row.try_get("album_artist").map_err(db_err)?;
    let format: String = row.try_get("album_format").map_err(db_err)?;
    let album_is_lossless: i64 = row.try_get("album_is_lossless").map_err(db_err)?;
    let is_favorite: i64 = row.try_get("is_favorite").map_err(db_err)?;
    let rating: Option<i64> = row.try_get("rating").map_err(db_err)?;
    let snippet: Option<String> = row.try_get("snippet").map_err(db_err)?;

    Ok(TrackListItem {
        id: track.id,
        album_id: track.album_id,
        disc_number: track.disc_number,
        track_number: track.track_number,
        title: track.title,
        artist: track.artist,
        album_title,
        album_artist,
        year,
        duration_ms: track.duration_ms,
        file_path: track.file_path,
        codec: track.codec,
        format,
        is_lossless: album_is_lossless != 0,
        bitrate_kbps: track.bitrate_kbps,
        sample_rate_hz: track.sample_rate_hz,
        bit_depth: track.bit_depth,
        channels: track.channels,
        play_count: track.play_count,
        last_played_at: track.last_played_at,
        added_at: track.added_at,
        missing_at: track.missing_at,
        rg_track_gain_db: track.rg_track_gain_db,
        rg_track_peak: track.rg_track_peak,
        rg_album_gain_db: track.rg_album_gain_db,
        rg_album_peak: track.rg_album_peak,
        favorite: is_favorite != 0,
        rating: rating.and_then(|value| i32::try_from(value).ok()),
        snippet,
    })
}

pub(super) fn row_to_album(row: &SqliteRow) -> CoreResult<Album> {
    let id_str: String = row.try_get("id").map_err(db_err)?;
    let added_str: String = row.try_get("added_at").map_err(db_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(db_err)?;
    let is_lossless_int: i64 = row.try_get("is_lossless").map_err(db_err)?;

    Ok(Album {
        id: parse_uuid(&id_str)?,
        album_artist: row.try_get("album_artist").map_err(db_err)?,
        title: row.try_get("title").map_err(db_err)?,
        normalized_key: row.try_get("normalized_key").map_err(db_err)?,
        year: row.try_get("year").map_err(db_err)?,
        release_date: row.try_get("release_date").map_err(db_err)?,
        format: row.try_get("format").map_err(db_err)?,
        is_lossless: is_lossless_int != 0,
        total_discs: row.try_get("total_discs").map_err(db_err)?,
        total_tracks: row.try_get("total_tracks").map_err(db_err)?,
        total_duration_ms: row.try_get("total_duration_ms").map_err(db_err)?,
        root_path: row.try_get("root_path").map_err(db_err)?,
        cover_path: row.try_get("cover_path").map_err(db_err)?,
        cover_hash: row.try_get("cover_hash").map_err(db_err)?,
        discogs_release_id: row.try_get("discogs_release_id").map_err(db_err)?,
        discogs_master_id: row.try_get("discogs_master_id").map_err(db_err)?,
        label: row.try_get("label").map_err(db_err)?,
        catalog_number: row.try_get("catalog_number").map_err(db_err)?,
        match_score: row.try_get("match_score").map_err(db_err)?,
        added_at: parse_dt(&added_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

pub(super) fn row_to_track(row: &SqliteRow) -> CoreResult<Track> {
    let id_str: String = row.try_get("id").map_err(db_err)?;
    let album_id_str: String = row.try_get("album_id").map_err(db_err)?;
    let is_lossless_int: i64 = row.try_get("is_lossless").map_err(db_err)?;
    let last_played: Option<String> = row.try_get("last_played_at").map_err(db_err)?;
    let integrity_verified: Option<String> =
        row.try_get("integrity_verified_at").map_err(db_err)?;
    let missing_at: Option<String> = row.try_get("missing_at").map_err(db_err)?;
    let has_cover_art: i64 = row.try_get("has_cover_art").map_err(db_err)?;
    let added_str: String = row.try_get("added_at").map_err(db_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(db_err)?;

    Ok(Track {
        id: parse_uuid(&id_str)?,
        album_id: parse_uuid(&album_id_str)?,
        disc_number: row.try_get("disc_number").map_err(db_err)?,
        track_number: row.try_get("track_number").map_err(db_err)?,
        title: row.try_get("title").map_err(db_err)?,
        artist: row.try_get("artist").map_err(db_err)?,
        duration_ms: row.try_get("duration_ms").map_err(db_err)?,
        file_path: row.try_get("file_path").map_err(db_err)?,
        file_size_bytes: row.try_get("file_size_bytes").map_err(db_err)?,
        file_mtime_unix: row.try_get("file_mtime_unix").map_err(db_err)?,
        xxh3_hash: row.try_get("xxh3_hash").map_err(db_err)?,
        codec: row.try_get("codec").map_err(db_err)?,
        is_lossless: is_lossless_int != 0,
        sample_rate_hz: row.try_get("sample_rate_hz").map_err(db_err)?,
        bit_depth: row.try_get("bit_depth").map_err(db_err)?,
        bitrate_kbps: row.try_get("bitrate_kbps").map_err(db_err)?,
        channels: row.try_get("channels").map_err(db_err)?,
        has_cover_art: has_cover_art != 0,
        rg_track_gain_db: row.try_get("rg_track_gain_db").map_err(db_err)?,
        rg_track_peak: row.try_get("rg_track_peak").map_err(db_err)?,
        rg_album_gain_db: row.try_get("rg_album_gain_db").map_err(db_err)?,
        rg_album_peak: row.try_get("rg_album_peak").map_err(db_err)?,
        play_count: row.try_get("play_count").map_err(db_err)?,
        last_played_at: parse_opt_dt(last_played)?,
        integrity_verified_at: parse_opt_dt(integrity_verified)?,
        missing_at: parse_opt_dt(missing_at)?,
        added_at: parse_dt(&added_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

/// Parses a user search string into FTS5 terms.
///
/// Bare words become prefix terms (`"word"*`); quoted substrings become exact
/// phrases (`"two words"`). Unsupported characters are stripped.
pub(super) fn parse_fts_terms(raw: &str) -> Vec<String> {
    fn push_term(raw: &str, quoted: bool, terms: &mut Vec<String>) {
        if quoted {
            let words: Vec<String> = raw
                .split_whitespace()
                .map(|word| {
                    word.chars()
                        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                        .collect::<String>()
                        .trim_matches('-')
                        .to_string()
                })
                .filter(|word| !word.is_empty())
                .collect();
            if !words.is_empty() {
                terms.push(format!("\"{}\"", words.join(" ")));
            }
            return;
        }
        let cleaned: String = raw
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let trimmed = cleaned.trim_matches('-');
        if !trimmed.is_empty() {
            terms.push(format!("\"{trimmed}\"*"));
        }
    }

    let mut terms = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        match ch {
            '"' => {
                if in_quotes {
                    let term = std::mem::take(&mut current);
                    push_term(&term, true, &mut terms);
                }
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                let term = std::mem::take(&mut current);
                push_term(&term, false, &mut terms);
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        let term = std::mem::take(&mut current);
        push_term(&term, in_quotes, &mut terms);
    }
    terms
}

pub(super) fn row_to_library_root(row: &SqliteRow) -> CoreResult<LibraryRoot> {
    let scan_enabled: i64 = row.try_get("scan_enabled").map_err(db_err)?;
    let write_enabled: i64 = row.try_get("write_enabled").map_err(db_err)?;
    let last_scanned: Option<String> = row.try_get("last_scanned_at").map_err(db_err)?;
    let created_str: String = row.try_get("created_at").map_err(db_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(db_err)?;
    Ok(LibraryRoot {
        root_path: row.try_get("root_path").map_err(db_err)?,
        label: row.try_get("label").map_err(db_err)?,
        scan_enabled: scan_enabled != 0,
        write_enabled: write_enabled != 0,
        last_scanned_at: parse_opt_dt(last_scanned)?,
        created_at: parse_dt(&created_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

pub(super) fn row_to_scan_run(row: &SqliteRow) -> CoreResult<ScanRun> {
    let id_str: String = row.try_get("id").map_err(db_err)?;
    let started_str: String = row.try_get("started_at").map_err(db_err)?;
    let finished: Option<String> = row.try_get("finished_at").map_err(db_err)?;
    let status_str: String = row.try_get("status").map_err(db_err)?;
    let status = ScanRunStatus::from_str_lossy(&status_str)
        .ok_or_else(|| CoreError::Database(format!("invalid scan run status: {status_str}")))?;
    Ok(ScanRun {
        id: parse_uuid(&id_str)?,
        root_path: row.try_get("root_path").map_err(db_err)?,
        started_at: parse_dt(&started_str)?,
        finished_at: parse_opt_dt(finished)?,
        status,
        scanned_files: row.try_get("scanned_files").map_err(db_err)?,
        unchanged_tracks: row.try_get("unchanged_tracks").map_err(db_err)?,
        indexed_tracks: row.try_get("indexed_tracks").map_err(db_err)?,
        missing_tracks: row.try_get("missing_tracks").map_err(db_err)?,
        error_message: row.try_get("error_message").map_err(db_err)?,
    })
}

pub(super) fn row_to_mutation_plan(row: &SqliteRow) -> CoreResult<MutationPlanRecord> {
    let id_str: String = row.try_get("id").map_err(db_err)?;
    let created_str: String = row.try_get("created_at").map_err(db_err)?;
    let applied_str: Option<String> = row.try_get("applied_at").map_err(db_err)?;
    let undone_str: Option<String> = row.try_get("undone_at").map_err(db_err)?;
    Ok(MutationPlanRecord {
        id: parse_uuid(&id_str)?,
        kind: row.try_get("kind").map_err(db_err)?,
        status: row.try_get("status").map_err(db_err)?,
        description: row.try_get("description").map_err(db_err)?,
        payload_json: row.try_get("payload_json").map_err(db_err)?,
        created_at: parse_dt(&created_str)?,
        applied_at: parse_opt_dt(applied_str)?,
        undone_at: parse_opt_dt(undone_str)?,
    })
}

pub(super) fn row_to_mutation_file(row: &SqliteRow) -> CoreResult<MutationFileRecord> {
    let plan_id_str: String = row.try_get("plan_id").map_err(db_err)?;
    Ok(MutationFileRecord {
        plan_id: parse_uuid(&plan_id_str)?,
        position: row.try_get("position").map_err(db_err)?,
        path: row.try_get("path").map_err(db_err)?,
        action: row.try_get("action").map_err(db_err)?,
        before_hash: row.try_get("before_hash").map_err(db_err)?,
        before_size: row.try_get("before_size").map_err(db_err)?,
        before_mtime_ns: row.try_get("before_mtime_ns").map_err(db_err)?,
        backup_path: row.try_get("backup_path").map_err(db_err)?,
        after_path: row.try_get("after_path").map_err(db_err)?,
        after_hash: row.try_get("after_hash").map_err(db_err)?,
        status: row.try_get("status").map_err(db_err)?,
    })
}

pub(super) fn row_to_mutation_plan_summary(row: &SqliteRow) -> CoreResult<MutationPlanSummary> {
    let id_str: String = row.try_get("id").map_err(db_err)?;
    let created_str: String = row.try_get("created_at").map_err(db_err)?;
    let applied_str: Option<String> = row.try_get("applied_at").map_err(db_err)?;
    let undone_str: Option<String> = row.try_get("undone_at").map_err(db_err)?;
    Ok(MutationPlanSummary {
        id: parse_uuid(&id_str)?,
        kind: row.try_get("kind").map_err(db_err)?,
        status: row.try_get("status").map_err(db_err)?,
        description: row.try_get("description").map_err(db_err)?,
        file_count: row.try_get("file_count").map_err(db_err)?,
        created_at: parse_dt(&created_str)?,
        applied_at: parse_opt_dt(applied_str)?,
        undone_at: parse_opt_dt(undone_str)?,
    })
}
