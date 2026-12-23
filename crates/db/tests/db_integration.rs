#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{Duration, Utc};
use pretty_assertions::assert_eq;
use soulcrate_core::{
    Album, AlbumQuery, AlbumSortField, DownloadRecord, DownloadStatus, FavoriteKind,
    LibraryRepository, LibraryRoot, PlaylistCreateRequest, PlaylistKind, ReviewQueueItem, ScanRun,
    ScanRunStatus, SortDirection, Tag, TagKind, Track, TrackQuery, TrackSortField, normalize_key,
};
use soulcrate_db::SqliteDb;
use tempfile::TempDir;
use uuid::Uuid;

fn sample_album(
    artist: &str,
    title: &str,
    format: &str,
    is_lossless: bool,
    master_id: Option<i64>,
) -> Album {
    let now = Utc::now();
    Album {
        id: Uuid::new_v4(),
        album_artist: artist.to_string(),
        title: title.to_string(),
        normalized_key: normalize_key(artist, title),
        year: Some(1997),
        release_date: Some("1997-09-22".to_string()),
        format: format.to_string(),
        is_lossless,
        total_discs: 1,
        total_tracks: 2,
        total_duration_ms: 480_000,
        root_path: format!("/music/{artist}/{title} [{format}]"),
        cover_path: None,
        cover_hash: None,
        discogs_release_id: Some(12345),
        discogs_master_id: master_id,
        label: Some("One Little Indian".to_string()),
        catalog_number: Some("TPLP71CD".to_string()),
        match_score: Some(0.95),
        added_at: now,
        updated_at: now,
    }
}

fn sample_track(
    album_id: Uuid,
    disc: i32,
    num: i32,
    title: &str,
    artist: &str,
    hash: &str,
) -> Track {
    let now = Utc::now();
    Track {
        id: Uuid::new_v4(),
        album_id,
        disc_number: disc,
        track_number: num,
        title: title.to_string(),
        artist: artist.to_string(),
        duration_ms: 240_000,
        file_path: format!("/music/{album_id}/{disc}-{num:02} - {title}.flac"),
        file_size_bytes: 25_000_000,
        file_mtime_unix: 1_700_000_000,
        xxh3_hash: hash.to_string(),
        codec: "flac".to_string(),
        is_lossless: true,
        sample_rate_hz: 44100,
        bit_depth: Some(16),
        bitrate_kbps: None,
        channels: 2,
        has_cover_art: false,
        rg_track_gain_db: Some(-6.5),
        rg_track_peak: Some(0.98),
        rg_album_gain_db: Some(-6.2),
        rg_album_peak: Some(0.99),
        play_count: 0,
        last_played_at: None,
        integrity_verified_at: Some(now),
        missing_at: None,
        added_at: now,
        updated_at: now,
    }
}

#[tokio::test]
async fn test_wal_mode_and_foreign_keys_enabled() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("soulcrate.db");
    let db = SqliteDb::connect(&db_path).await.unwrap();

    let journal_mode: String = sqlx::query_scalar("PRAGMA journal_mode;")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");

    let fk_enabled: i64 = sqlx::query_scalar("PRAGMA foreign_keys;")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(fk_enabled, 1);
}

#[tokio::test]
async fn test_upsert_album_tracks_tags_and_get() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let mut album = sample_album("Portishead", "Dummy", "FLAC", true, Some(555));
    let t2 = sample_track(album.id, 1, 2, "Sour Times", "Portishead", "hash2");
    let t1 = sample_track(album.id, 1, 1, "Mysterons", "Portishead", "hash1");
    let tags = vec![
        Tag {
            name: "Trip Hop".to_string(),
            kind: TagKind::Style,
        },
        Tag {
            name: "Electronic".to_string(),
            kind: TagKind::Genre,
        },
    ];

    db.upsert_album(&album, &[t2.clone(), t1.clone()], &tags)
        .await
        .unwrap();

    let fetched = db.get_album(album.id).await.unwrap().unwrap();
    assert_eq!(fetched.album.title, "Dummy");
    assert_eq!(fetched.tracks.len(), 2);
    // Ordered by disc_number, track_number
    assert_eq!(fetched.tracks[0].title, "Mysterons");
    assert_eq!(fetched.tracks[1].title, "Sour Times");
    assert_eq!(fetched.tags.len(), 2);

    // Upsert update
    album.title = "Dummy (Deluxe)".to_string();
    db.upsert_album(&album, &[t1, t2], &tags).await.unwrap();
    let updated = db.get_album(album.id).await.unwrap().unwrap();
    assert_eq!(updated.album.title, "Dummy (Deluxe)");
}

#[tokio::test]
async fn test_fts5_search_diacritics_and_triggers() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let mut album = sample_album("Björk", "Homogénic", "FLAC", true, Some(34486));
    let t1 = sample_track(album.id, 1, 1, "Hunter", "Björk", "bjork_h1");
    let t2 = sample_track(album.id, 1, 2, "Jóga", "Björk", "bjork_h2");
    let tags = vec![Tag {
        name: "Trip Hop".to_string(),
        kind: TagKind::Style,
    }];

    db.upsert_album(&album, &[t1, t2], &tags).await.unwrap();

    // Diacritic-insensitive search
    let hits = db.search_fts("bjork joga", 10, 0).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].track_title, "Jóga");

    // Update album title -> trigger updates FTS5
    album.title = "Homogenic Remaster".to_string();
    db.upsert_album(&album, &[], &tags).await.unwrap();
    let hits_updated = db.search_fts("remaster", 10, 0).await.unwrap();
    assert_eq!(hits_updated.len(), 2);

    // Add tag -> trigger updates library_fts.tags_text
    db.add_album_tag(
        album.id,
        &Tag {
            name: "Electronic".to_string(),
            kind: TagKind::Genre,
        },
    )
    .await
    .unwrap();
    let hits_tag = db.search_fts("electronic", 10, 0).await.unwrap();
    assert_eq!(hits_tag.len(), 2);

    // Remove tag -> trigger removes tag from library_fts.tags_text
    db.remove_album_tag(album.id, "Electronic", TagKind::Genre)
        .await
        .unwrap();
    let hits_after_remove = db.search_fts("electronic", 10, 0).await.unwrap();
    assert_eq!(hits_after_remove.len(), 0);

    // Delete album -> cascade deletes tracks -> trigger cleans library_fts
    db.delete_album(album.id).await.unwrap();
    let hits_after_delete = db.search_fts("bjork", 10, 0).await.unwrap();
    assert_eq!(hits_after_delete.len(), 0);
}

#[tokio::test]
async fn test_duplicate_detection_by_normalized_key_and_discogs_master() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let mp3_album = sample_album(
        "The Beatles",
        "Abbey Road (Remastered)",
        "MP3",
        false,
        Some(24047),
    );
    db.upsert_album(&mp3_album, &[], &[]).await.unwrap();

    // Match by normalized_key even without master_id
    let by_key = db
        .find_duplicates(&normalize_key("Beatles", "Abbey Road [FLAC]"), None)
        .await
        .unwrap();
    assert_eq!(by_key.len(), 1);
    assert_eq!(by_key[0].id, mp3_album.id);

    // Match by discogs_master_id even if title differs
    let by_master = db
        .find_duplicates("completely different::key", Some(24047))
        .await
        .unwrap();
    assert_eq!(by_master.len(), 1);
    assert_eq!(by_master[0].id, mp3_album.id);
}

#[tokio::test]
async fn test_find_track_by_hash() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let album = sample_album("Massive Attack", "Mezzanine", "FLAC", true, None);
    let track = sample_track(
        album.id,
        1,
        1,
        "Angel",
        "Massive Attack",
        "deadbeef12345678",
    );
    db.upsert_album(&album, std::slice::from_ref(&track), &[])
        .await
        .unwrap();

    let found = db.find_track_by_hash("deadbeef12345678").await.unwrap();
    assert!(found.is_some());
    assert_eq!(found.unwrap().id, track.id);

    let missing = db.find_track_by_hash("nonexistent").await.unwrap();
    assert!(missing.is_none());
}

#[tokio::test]
async fn test_downloads_resume_offset_and_review_queue() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let now = Utc::now();
    let dl = DownloadRecord {
        id: Uuid::new_v4(),
        batch_id: Some("batch-001".to_string()),
        soulseek_username: "user_flac".to_string(),
        remote_path: "@@music\\Album\\01.flac".to_string(),
        staging_path: Some("/staging/batch-001/01.flac.soulcrate.part".to_string()),
        total_bytes: 30_000_000,
        downloaded_bytes: 10_000_000,
        resume_offset_bytes: 10_000_000,
        status: DownloadStatus::Downloading,
        priority: 10,
        retry_count: 1,
        max_retries: 5,
        next_retry_at: None,
        error_message: None,
        conversion_profile: None,
        album_id: None,
        created_at: now,
        updated_at: now,
    };

    db.upsert_download(&dl).await.unwrap();
    db.update_download_progress(dl.id, 15_000_000, 15_000_000, DownloadStatus::Paused)
        .await
        .unwrap();

    let fetched = db.get_download(dl.id).await.unwrap().unwrap();
    assert_eq!(fetched.resume_offset_bytes, 15_000_000);
    assert_eq!(fetched.status, DownloadStatus::Paused);

    let review = ReviewQueueItem {
        id: Uuid::new_v4(),
        batch_id: "batch-001".to_string(),
        staging_dir: "/staging/batch-001".to_string(),
        detected_artist: Some("Unknown".to_string()),
        detected_album: Some("Live Bootleg".to_string()),
        track_count: 8,
        best_score: 0.72,
        candidates_json: "[]".to_string(),
        status: "pending".to_string(),
        selected_release_id: None,
        created_at: now,
        resolved_at: None,
    };
    db.enqueue_review(&review).await.unwrap();
    let pending = db.list_pending_reviews().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].batch_id, "batch-001");
}

#[tokio::test]
async fn test_discogs_cache_set_get_and_expiry() {
    let db = SqliteDb::connect_in_memory().await.unwrap();

    db.set_discogs_cache(
        "release:12345",
        r#"{"id":12345,"title":"Dummy"}"#,
        Some("\"etag-1\""),
        Utc::now() + Duration::hours(24),
    )
    .await
    .unwrap();

    let hit = db.get_discogs_cache("release:12345").await.unwrap();
    assert!(hit.is_some());
    assert!(hit.unwrap().contains("Dummy"));

    db.set_discogs_cache(
        "release:expired",
        r#"{"id":999}"#,
        None,
        Utc::now() - Duration::minutes(5),
    )
    .await
    .unwrap();

    let miss = db.get_discogs_cache("release:expired").await.unwrap();
    assert!(miss.is_none());
}

#[tokio::test]
async fn test_upsert_preserves_stats_and_replaces_derived_tags() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let album = sample_album("Portishead", "Dummy", "FLAC", true, Some(555));
    let mut track = sample_track(album.id, 1, 1, "Mysterons", "Portishead", "hash1");
    let tags = vec![
        Tag {
            name: "Electronic".to_string(),
            kind: TagKind::Genre,
        },
        Tag {
            name: "Trip Hop".to_string(),
            kind: TagKind::Style,
        },
    ];
    db.upsert_album(&album, std::slice::from_ref(&track), &tags)
        .await
        .unwrap();
    let original_added = db.get_album(album.id).await.unwrap().unwrap().tracks[0].added_at;

    // Simulate playback stats + a manual custom tag
    sqlx::query("UPDATE tracks SET play_count = 7, last_played_at = ?1 WHERE id = ?2")
        .bind("2025-01-02T03:04:05.000Z")
        .bind(track.id.to_string())
        .execute(db.pool())
        .await
        .unwrap();
    db.add_album_tag(
        album.id,
        &Tag {
            name: "favorite".to_string(),
            kind: TagKind::Custom,
        },
    )
    .await
    .unwrap();

    // Content changes: new title + derived genre/style change
    track.title = "Mysterons (Remaster)".to_string();
    let new_tags = vec![
        Tag {
            name: "Trip Hop".to_string(),
            kind: TagKind::Genre,
        },
        Tag {
            name: "Downtempo".to_string(),
            kind: TagKind::Style,
        },
    ];
    db.upsert_album(&album, std::slice::from_ref(&track), &new_tags)
        .await
        .unwrap();

    let loaded = db.get_album(album.id).await.unwrap().unwrap();
    assert_eq!(loaded.tracks[0].title, "Mysterons (Remaster)");
    assert_eq!(loaded.tracks[0].play_count, 7);
    assert!(loaded.tracks[0].last_played_at.is_some());
    assert_eq!(loaded.tracks[0].added_at, original_added);

    let tag_pairs: Vec<(String, TagKind)> = loaded
        .tags
        .iter()
        .map(|t| (t.name.clone(), t.kind))
        .collect();
    assert!(tag_pairs.contains(&("Trip Hop".to_string(), TagKind::Genre)));
    assert!(tag_pairs.contains(&("Downtempo".to_string(), TagKind::Style)));
    assert!(tag_pairs.contains(&("favorite".to_string(), TagKind::Custom)));
    assert!(!tag_pairs.iter().any(|(n, _)| n == "Electronic"));

    assert_eq!(db.search_fts("Downtempo", 10, 0).await.unwrap().len(), 1);
    assert_eq!(db.search_fts("Electronic", 10, 0).await.unwrap().len(), 0);
}

#[tokio::test]
async fn test_mark_tracks_missing_hides_from_search_and_list_albums_and_revives() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let album = sample_album("Massive Attack", "Mezzanine", "FLAC", true, None);
    let track = sample_track(album.id, 1, 1, "Angel", "Massive Attack", "hash-angel");
    db.upsert_album(&album, std::slice::from_ref(&track), &[])
        .await
        .unwrap();

    assert_eq!(db.list_albums(None, None, 10, 0).await.unwrap().len(), 1);
    assert_eq!(db.search_fts("Angel", 10, 0).await.unwrap().len(), 1);

    assert_eq!(db.mark_tracks_missing(&[track.id]).await.unwrap(), 1);
    // Idempotent: already-missing tracks are not counted twice
    assert_eq!(db.mark_tracks_missing(&[track.id]).await.unwrap(), 0);

    let loaded = db.get_album(album.id).await.unwrap().unwrap();
    assert!(loaded.tracks[0].missing_at.is_some());
    assert_eq!(db.search_fts("Angel", 10, 0).await.unwrap().len(), 0);
    assert_eq!(db.list_albums(None, None, 10, 0).await.unwrap().len(), 0);

    // Row still discoverable for incremental scans / health reporting
    let under_root = db.list_tracks_under_root(&album.root_path).await.unwrap();
    assert_eq!(under_root.len(), 1);

    // Re-upserting the track (file reappeared) clears missing_at and re-indexes FTS
    db.upsert_album(&album, std::slice::from_ref(&track), &[])
        .await
        .unwrap();
    let revived = db.get_album(album.id).await.unwrap().unwrap();
    assert!(revived.tracks[0].missing_at.is_none());
    assert_eq!(db.search_fts("Angel", 10, 0).await.unwrap().len(), 1);
    assert_eq!(db.list_albums(None, None, 10, 0).await.unwrap().len(), 1);
}

#[tokio::test]
async fn test_library_roots_scan_runs_and_root_scoped_queries() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let now = Utc::now();
    let mut album = sample_album("Portishead", "Dummy", "FLAC", true, None);
    album.root_path = "/music/Portishead/Dummy".to_string();
    let mut track = sample_track(album.id, 1, 1, "Mysterons", "Portishead", "hash-root");
    track.file_path = "/music/Portishead/Dummy/01 - Mysterons.flac".to_string();
    db.upsert_album(
        &album,
        std::slice::from_ref(&track),
        &[Tag {
            name: "Electronic".to_string(),
            kind: TagKind::Genre,
        }],
    )
    .await
    .unwrap();

    db.touch_library_root("/music", now).await.unwrap();
    let roots = db.list_library_roots().await.unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].root_path, "/music");
    assert!(roots[0].last_scanned_at.is_some());

    let manual = LibraryRoot {
        root_path: "/nas/musica".to_string(),
        label: Some("NAS".to_string()),
        scan_enabled: true,
        write_enabled: false,
        last_scanned_at: None,
        created_at: now,
        updated_at: now,
    };
    db.upsert_library_root(&manual).await.unwrap();
    assert_eq!(db.list_library_roots().await.unwrap().len(), 2);
    db.set_library_root_write_enabled("/nas/musica", true)
        .await
        .unwrap();
    let roots = db.list_library_roots().await.unwrap();
    assert!(
        roots
            .iter()
            .find(|root| root.root_path == "/nas/musica")
            .unwrap()
            .write_enabled
    );
    assert!(
        db.set_library_root_write_enabled("/missing", true)
            .await
            .is_err()
    );
    db.delete_library_root("/nas/musica").await.unwrap();
    assert_eq!(db.list_library_roots().await.unwrap().len(), 1);

    assert_eq!(db.list_tracks_under_root("/music").await.unwrap().len(), 1);
    assert_eq!(db.list_albums_under_root("/music").await.unwrap().len(), 1);
    assert_eq!(db.list_tracks_under_root("/other").await.unwrap().len(), 0);
    let tags = db.list_album_tags_under_root("/music").await.unwrap();
    assert_eq!(tags.get(&album.id).map(Vec::len), Some(1));

    let run = ScanRun {
        id: Uuid::new_v4(),
        root_path: "/music".to_string(),
        started_at: now,
        finished_at: Some(now),
        status: ScanRunStatus::Completed,
        scanned_files: 1,
        unchanged_tracks: 0,
        indexed_tracks: 1,
        missing_tracks: 0,
        error_message: None,
    };
    db.begin_scan_run(run.id, &run.root_path, now)
        .await
        .unwrap();
    db.finish_scan_run(&run).await.unwrap();
    let runs = db.list_scan_runs(Some("/music"), 10).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, ScanRunStatus::Completed);
    assert_eq!(runs[0].indexed_tracks, 1);
    assert_eq!(runs[0].scanned_files, 1);
}

/// Seeds three albums (2 FLAC lossless, 1 MP3 lossy) across genres/years.
/// Returns `(mysterons, angel, dark_entries)` track rows.
async fn seed_phase2_library(db: &SqliteDb) -> (Track, Track, Track) {
    let mut dummy = sample_album("Portishead", "Dummy", "FLAC", true, None);
    dummy.year = Some(1994);
    dummy.root_path = "/music/Portishead/Dummy".to_string();
    let mysterons = sample_track(dummy.id, 1, 1, "Mysterons", "Portishead", "h-dummy-1");
    let sour_times = sample_track(dummy.id, 1, 2, "Sour Times", "Portishead", "h-dummy-2");
    db.upsert_album(
        &dummy,
        &[mysterons.clone(), sour_times],
        &[
            Tag {
                name: "Electronic".to_string(),
                kind: TagKind::Genre,
            },
            Tag {
                name: "Trip Hop".to_string(),
                kind: TagKind::Style,
            },
        ],
    )
    .await
    .unwrap();

    let mut mezzanine = sample_album("Massive Attack", "Mezzanine", "FLAC", true, None);
    mezzanine.year = Some(1998);
    mezzanine.root_path = "/music/Massive Attack/Mezzanine".to_string();
    let angel = sample_track(mezzanine.id, 1, 1, "Angel", "Massive Attack", "h-mezz-1");
    db.upsert_album(
        &mezzanine,
        std::slice::from_ref(&angel),
        &[Tag {
            name: "Electronic".to_string(),
            kind: TagKind::Genre,
        }],
    )
    .await
    .unwrap();

    let mut flat_field = sample_album("Bauhaus", "In The Flat Field", "MP3", false, None);
    flat_field.year = Some(1980);
    flat_field.root_path = "/music/Bauhaus/In The Flat Field".to_string();
    let dark_entries = sample_track(
        flat_field.id,
        1,
        1,
        "Dark Entries",
        "Bauhaus",
        "h-bauhaus-1",
    );
    db.upsert_album(
        &flat_field,
        std::slice::from_ref(&dark_entries),
        &[Tag {
            name: "Post-Punk".to_string(),
            kind: TagKind::Genre,
        }],
    )
    .await
    .unwrap();

    (mysterons, angel, dark_entries)
}

#[tokio::test]
async fn test_paged_albums_filters_sort_pagination_and_facets() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let _tracks = seed_phase2_library(&db).await;

    let all = db.list_albums_page(&AlbumQuery::default()).await.unwrap();
    assert_eq!(all.total, 3);
    let artists: Vec<&str> = all.items.iter().map(|a| a.album_artist.as_str()).collect();
    assert_eq!(artists, vec!["Bauhaus", "Massive Attack", "Portishead"]);

    let electronic = db
        .list_albums_page(&AlbumQuery {
            genre: Some("Electronic".to_string()),
            ..AlbumQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(electronic.total, 2);

    let lossy_only = db
        .list_albums_page(&AlbumQuery {
            lossless: Some(false),
            ..AlbumQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(lossy_only.total, 1);
    assert_eq!(lossy_only.items[0].format, "MP3");

    let old = db
        .list_albums_page(&AlbumQuery {
            year_max: Some(1990),
            ..AlbumQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(old.total, 1);
    assert_eq!(old.items[0].title, "In The Flat Field");

    let newest_first = db
        .list_albums_page(&AlbumQuery {
            sort: AlbumSortField::Year,
            direction: SortDirection::Desc,
            ..AlbumQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(newest_first.items[0].title, "Mezzanine");
    assert_eq!(newest_first.items[2].title, "In The Flat Field");

    let page = db
        .list_albums_page(&AlbumQuery {
            limit: 1,
            offset: 1,
            ..AlbumQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].album_artist, "Massive Attack");

    let facets = db.list_facets().await.unwrap();
    assert_eq!(facets.genres.len(), 2);
    assert_eq!(
        facets.years.iter().map(|y| y.year).collect::<Vec<_>>(),
        vec![1998, 1994, 1980]
    );
    assert_eq!(facets.formats.len(), 2);
    assert!(
        facets
            .formats
            .iter()
            .any(|f| f.format == "FLAC" && f.is_lossless && f.count == 2)
    );
}

#[tokio::test]
async fn test_paged_tracks_filters_search_snippets_sort_and_id_lookup() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let (_mysterons, angel, dark_entries) = seed_phase2_library(&db).await;

    let all_tracks = db.list_tracks_page(&TrackQuery::default()).await.unwrap();
    assert_eq!(all_tracks.total, 4);
    assert_eq!(all_tracks.items[0].album_title, "In The Flat Field");

    let electronic_tracks = db
        .list_tracks_page(&TrackQuery {
            genre: Some("Electronic".to_string()),
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(electronic_tracks.total, 3);

    let mp3_tracks = db
        .list_tracks_page(&TrackQuery {
            format: Some("mp3".to_string()),
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(mp3_tracks.total, 1);
    assert!(!mp3_tracks.items[0].is_lossless);
    assert_eq!(mp3_tracks.items[0].title, "Dark Entries");

    let sorted_titles = db
        .list_tracks_page(&TrackQuery {
            sort: TrackSortField::Title,
            direction: SortDirection::Asc,
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    let titles: Vec<&str> = sorted_titles
        .items
        .iter()
        .map(|t| t.title.as_str())
        .collect();
    assert_eq!(
        titles,
        vec!["Angel", "Dark Entries", "Mysterons", "Sour Times"]
    );

    let searched = db
        .list_tracks_page(&TrackQuery {
            search: Some("Mysterons".to_string()),
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(searched.total, 1);
    assert_eq!(searched.items[0].title, "Mysterons");
    let snippet = searched.items[0].snippet.clone().unwrap_or_default();
    assert!(snippet.contains("Mysterons"), "snippet: {snippet}");
    assert!(
        snippet.contains('⟪'),
        "snippet should mark matches: {snippet}"
    );

    let searched_filtered_out = db
        .list_tracks_page(&TrackQuery {
            search: Some("Angel".to_string()),
            format: Some("MP3".to_string()),
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(searched_filtered_out.total, 0);

    let relevance = db
        .list_tracks_page(&TrackQuery {
            search: Some("Portishead".to_string()),
            sort: TrackSortField::Relevance,
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(relevance.total, 2);

    // Lookup by ids keeps the requested order
    let ordered = db
        .list_tracks_by_ids(&[dark_entries.id, angel.id])
        .await
        .unwrap();
    assert_eq!(
        ordered.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![dark_entries.id, angel.id]
    );
}

#[tokio::test]
async fn test_fts_search_or_fallback_and_quoted_phrase() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let mut album = sample_album(
        "Pink Floyd",
        "The Dark Side of the Moon",
        "FLAC",
        true,
        None,
    );
    album.root_path = "/music/Pink Floyd/Dark Side".to_string();
    let eclipse = sample_track(album.id, 1, 1, "Eclipse", "Pink Floyd", "h-pf-1");
    db.upsert_album(&album, std::slice::from_ref(&eclipse), &[])
        .await
        .unwrap();

    // AND finds nothing; the OR fallback still returns the matching term
    let fallback = db.search_fts("eclipse zzznope", 10, 0).await.unwrap();
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].track_title, "Eclipse");
    assert!(fallback[0].snippet.contains('⟪'));

    // Quoted phrase matches the album title
    let phrase = db.search_fts("\"dark side\"", 10, 0).await.unwrap();
    assert_eq!(phrase.len(), 1);
}

#[tokio::test]
async fn test_library_health_report_and_autotag_candidates() {
    let db = SqliteDb::connect_in_memory().await.unwrap();

    // Complete lossless album: year, genre, local cover and Discogs id present.
    let mut lossless = sample_album("Portishead", "Dummy", "FLAC", true, Some(700));
    lossless.root_path = "/music/Portishead/Dummy [FLAC]".to_string();
    lossless.cover_path = Some("/music/Portishead/Dummy [FLAC]/cover.jpg".to_string());
    lossless.discogs_release_id = Some(101);
    let lossless_track = sample_track(lossless.id, 1, 1, "Mysterons", "Portishead", "h-health-1");
    db.upsert_album(
        &lossless,
        std::slice::from_ref(&lossless_track),
        &[Tag {
            name: "Electronic".to_string(),
            kind: TagKind::Genre,
        }],
    )
    .await
    .unwrap();

    // Lossy duplicate of the same album: no year, genre, cover or Discogs id.
    let mut lossy = sample_album("Portishead", "Dummy (Deluxe)", "MP3", false, Some(700));
    lossy.root_path = "/music/Portishead/Dummy [MP3]".to_string();
    lossy.discogs_release_id = None;
    lossy.year = None;
    let lossy_track = sample_track(lossy.id, 1, 1, "Mysterons", "Portishead", "h-health-2");
    db.upsert_album(&lossy, std::slice::from_ref(&lossy_track), &[])
        .await
        .unwrap();

    // Incomplete album with embedded cover art and one missing track.
    let mut mezzanine = sample_album("Massive Attack", "Mezzanine", "FLAC", true, None);
    mezzanine.root_path = "/music/Massive Attack/Mezzanine".to_string();
    mezzanine.discogs_release_id = None;
    let mut m1 = sample_track(mezzanine.id, 1, 1, "Angel", "Massive Attack", "h-health-3");
    m1.has_cover_art = true;
    let m2 = sample_track(
        mezzanine.id,
        1,
        2,
        "Teardrop",
        "Massive Attack",
        "h-health-4",
    );
    db.upsert_album(&mezzanine, &[m1, m2.clone()], &[])
        .await
        .unwrap();
    assert_eq!(db.mark_tracks_missing(&[m2.id]).await.unwrap(), 1);

    let report = db.library_health_report().await.unwrap();
    assert_eq!(report.total_albums, 3);
    assert_eq!(report.total_tracks, 3);
    assert_eq!(report.total_missing_tracks, 1);
    assert_eq!(report.missing_tracks.len(), 1);
    assert_eq!(report.missing_tracks[0].track_id, m2.id);
    assert_eq!(report.missing_tracks[0].album_title, "Mezzanine");

    assert_eq!(report.total_duplicate_groups, 1);
    assert_eq!(report.duplicate_albums.len(), 1);
    assert_eq!(report.duplicate_albums[0].albums.len(), 2);

    assert_eq!(report.total_lossy_upgrade_groups, 1);
    assert_eq!(report.lossy_upgrades.len(), 1);
    assert_eq!(report.lossy_upgrades[0].lossless.len(), 1);
    assert_eq!(report.lossy_upgrades[0].lossy.len(), 1);

    assert_eq!(report.total_incomplete_albums, 2);
    let lossy_info = report
        .incomplete_albums
        .iter()
        .find(|info| info.album.id == lossy.id)
        .unwrap();
    for issue in [
        "missing_year",
        "missing_genre",
        "missing_cover",
        "missing_discogs",
    ] {
        assert!(
            lossy_info.issues.iter().any(|i| i == issue),
            "missing issue {issue}: {:?}",
            lossy_info.issues
        );
    }
    let mezz_info = report
        .incomplete_albums
        .iter()
        .find(|info| info.album.id == mezzanine.id)
        .unwrap();
    assert!(
        !mezz_info
            .issues
            .iter()
            .any(|issue| issue == "missing_cover" || issue == "missing_year")
    );
    assert!(
        mezz_info
            .issues
            .iter()
            .any(|issue| issue == "missing_discogs")
    );

    let candidates = db.list_autotag_candidate_ids(10).await.unwrap();
    assert!(candidates.contains(&lossy.id));
    assert!(candidates.contains(&mezzanine.id));
    assert!(!candidates.contains(&lossless.id));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_personal_library_playlists_favorites_ratings() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let (mysterons, angel, dark_entries) = seed_phase2_library(&db).await;

    db.set_favorite(FavoriteKind::Track, angel.id, true)
        .await
        .unwrap();
    db.set_rating(FavoriteKind::Track, angel.id, Some(5))
        .await
        .unwrap();
    db.set_rating(FavoriteKind::Track, dark_entries.id, Some(2))
        .await
        .unwrap();
    db.set_favorite(FavoriteKind::Album, dark_entries.album_id, true)
        .await
        .unwrap();

    let favorites = db
        .list_tracks_page(&TrackQuery {
            favorites_only: true,
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(favorites.total, 1);
    assert_eq!(favorites.items[0].id, angel.id);
    assert!(favorites.items[0].favorite);
    assert_eq!(favorites.items[0].rating, Some(5));

    let rated = db
        .list_tracks_page(&TrackQuery {
            min_rating: Some(4),
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(rated.total, 1);
    assert_eq!(rated.items[0].id, angel.id);

    let fav_albums = db
        .list_albums_page(&AlbumQuery {
            favorites_only: true,
            ..AlbumQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(fav_albums.total, 2);
    assert!(
        fav_albums
            .items
            .iter()
            .any(|a| a.id == dark_entries.album_id)
    );

    assert!(
        db.set_rating(FavoriteKind::Track, angel.id, Some(9))
            .await
            .is_err()
    );

    let created = db
        .create_playlist(&PlaylistCreateRequest {
            name: "Favoritas".to_string(),
            description: Some("Selección personal".to_string()),
            kind: PlaylistKind::Static,
            filter: None,
        })
        .await
        .unwrap();
    assert_eq!(created.kind, PlaylistKind::Static);
    assert_eq!(created.track_count, 0);

    assert!(
        db.create_playlist(&PlaylistCreateRequest {
            name: "favoritas".to_string(),
            description: None,
            kind: PlaylistKind::Static,
            filter: None,
        })
        .await
        .is_err()
    );

    let with_tracks = db
        .add_tracks_to_playlist(created.id, &[angel.id, mysterons.id, angel.id])
        .await
        .unwrap();
    assert_eq!(with_tracks.total, 2);
    assert_eq!(with_tracks.items[0].id, angel.id);
    assert_eq!(with_tracks.items[1].id, mysterons.id);

    let removed = db
        .remove_track_from_playlist(created.id, angel.id)
        .await
        .unwrap();
    assert_eq!(removed.total, 1);
    assert_eq!(removed.items[0].id, mysterons.id);

    let smart = db
        .create_playlist(&PlaylistCreateRequest {
            name: "Electronicas 4+".to_string(),
            description: None,
            kind: PlaylistKind::Smart,
            filter: Some(TrackQuery {
                genre: Some("Electronic".to_string()),
                min_rating: Some(4),
                sort: TrackSortField::Title,
                direction: SortDirection::Asc,
                ..TrackQuery::default()
            }),
        })
        .await
        .unwrap();
    assert_eq!(smart.kind, PlaylistKind::Smart);
    assert_eq!(smart.track_count, 1);

    let detail = db.get_playlist(smart.id).await.unwrap().unwrap();
    assert_eq!(detail.total, 1);
    assert_eq!(detail.items[0].id, angel.id);

    assert!(
        db.add_tracks_to_playlist(smart.id, &[mysterons.id])
            .await
            .is_err()
    );

    let list = db.list_playlists().await.unwrap();
    assert_eq!(list.len(), 2);
    assert!(
        list.iter()
            .any(|p| p.name == "Favoritas" && p.track_count == 1)
    );
    assert!(
        list.iter()
            .any(|p| p.name == "Electronicas 4+" && p.track_count == 1)
    );

    db.delete_playlist(created.id).await.unwrap();
    assert!(db.get_playlist(created.id).await.unwrap().is_none());
}

#[tokio::test]
async fn test_play_history_stats_dashboard_and_persisted_queue() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let (mysterons, angel, _dark_entries) = seed_phase2_library(&db).await;

    db.record_play(angel.id).await.unwrap();
    db.record_play(angel.id).await.unwrap();
    db.record_play(mysterons.id).await.unwrap();

    let page = db.list_tracks_page(&TrackQuery::default()).await.unwrap();
    let angel_item = page.items.iter().find(|t| t.id == angel.id).unwrap();
    assert_eq!(angel_item.play_count, 2);
    assert!(angel_item.last_played_at.is_some());

    let history_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM play_history")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(history_count, 3);

    let dash = db.library_dashboard().await.unwrap();
    assert_eq!(dash.total_albums, 3);
    assert_eq!(dash.total_tracks, 4);
    assert_eq!(dash.lossless_albums, 2);
    assert_eq!(dash.lossy_albums, 1);
    assert_eq!(dash.total_plays, 3);
    assert_eq!(dash.added_last_30_days, 3);
    assert_eq!(dash.recently_added.len(), 3);
    assert_eq!(dash.top_played.len(), 2);
    assert_eq!(dash.top_played[0].track_id, angel.id);
    assert_eq!(dash.top_played[0].play_count, 2);
    assert_eq!(dash.decades.len(), 2);
    assert_eq!(dash.decades[0].decade, 1990);
    assert_eq!(dash.decades[0].albums, 2);
    assert_eq!(dash.decades[1].decade, 1980);
    assert_eq!(dash.decades[1].albums, 1);

    db.save_player_queue(&[angel.id, mysterons.id], 1)
        .await
        .unwrap();
    let (ids, index) = db.load_player_queue().await.unwrap();
    assert_eq!(ids, vec![angel.id, mysterons.id]);
    assert_eq!(index, 1);

    db.save_queue_index(0).await.unwrap();
    assert_eq!(db.load_player_queue().await.unwrap().1, 0);

    let playables = db
        .queued_playables(&[mysterons.id, angel.id])
        .await
        .unwrap();
    assert_eq!(
        playables.iter().map(|p| p.track_id).collect::<Vec<_>>(),
        vec![mysterons.id, angel.id]
    );
}
