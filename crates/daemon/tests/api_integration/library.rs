use chrono::Utc;
use futures_util::StreamExt;
use pretty_assertions::assert_eq;
use soulcrate_core::{
    Album, AppEvent, EventBus, LibraryRepository, MetadataStore, PlayerSnapshot, ReviewQueueItem,
    SearchHit, Tag, TagKind, Track, normalize_key,
};
use soulcrate_daemon::build_router;
use soulcrate_db::SqliteDb;
use soulcrate_library::LoftyMetadataStore;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use crate::common::*;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_http_api_health_search_player_and_reviews() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);

    let now = Utc::now();
    let album_id = Uuid::new_v4();
    let album = Album {
        id: album_id,
        album_artist: "Portishead".to_string(),
        title: "Dummy".to_string(),
        normalized_key: normalize_key("Portishead", "Dummy"),
        year: Some(1994),
        release_date: Some("1994-08-22".to_string()),
        format: "FLAC".to_string(),
        is_lossless: true,
        total_discs: 1,
        total_tracks: 1,
        total_duration_ms: 300_000,
        root_path: "/music/Portishead/Dummy".to_string(),
        cover_path: None,
        cover_hash: None,
        discogs_release_id: Some(1234),
        discogs_master_id: Some(5678),
        label: Some("Go! Discs".to_string()),
        catalog_number: Some("828 522-2".to_string()),
        match_score: Some(0.98),
        added_at: now,
        updated_at: now,
    };
    let track = Track {
        id: Uuid::new_v4(),
        album_id,
        disc_number: 1,
        track_number: 1,
        title: "Mysterons".to_string(),
        artist: "Portishead".to_string(),
        duration_ms: 300_000,
        file_path: "/music/Portishead/Dummy/1-01 - Mysterons.flac".to_string(),
        file_size_bytes: 30_000_000,
        file_mtime_unix: 1_700_000_000,
        xxh3_hash: "abc123".to_string(),
        codec: "flac".to_string(),
        is_lossless: true,
        sample_rate_hz: 44100,
        bit_depth: Some(16),
        bitrate_kbps: None,
        channels: 2,
        has_cover_art: false,
        rg_track_gain_db: None,
        rg_track_peak: None,
        rg_album_gain_db: None,
        rg_album_peak: None,
        play_count: 0,
        last_played_at: None,
        integrity_verified_at: Some(now),
        missing_at: None,
        added_at: now,
        updated_at: now,
    };
    db.upsert_album(
        &album,
        &[track],
        &[Tag {
            name: "Trip Hop".to_string(),
            kind: TagKind::Style,
        }],
    )
    .await
    .unwrap();

    db.enqueue_review(&ReviewQueueItem {
        id: Uuid::new_v4(),
        batch_id: "batch-rev".to_string(),
        staging_dir: "/staging/batch-rev".to_string(),
        detected_artist: Some("Unknown".to_string()),
        detected_album: Some("Bootleg".to_string()),
        track_count: 5,
        best_score: 0.71,
        candidates_json: "[]".to_string(),
        status: "pending".to_string(),
        selected_release_id: None,
        created_at: now,
        resolved_at: None,
    })
    .await
    .unwrap();

    let state = make_test_state(db, bus);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });

    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let health: serde_json::Value = client
        .get(format!("{base}/api/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["status"], "ok");

    let hits: Vec<SearchHit> = client
        .get(format!("{base}/api/library/search?q=Portishead"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].track_title, "Mysterons");

    let album_resp = client
        .get(format!("{base}/api/library/albums/{album_id}"))
        .send()
        .await
        .unwrap();
    assert!(album_resp.status().is_success());

    let cmd_resp = client
        .post(format!("{base}/api/player/command"))
        .json(&serde_json::json!({ "action": "set_volume", "volume": 0.5 }))
        .send()
        .await
        .unwrap();
    assert!(cmd_resp.status().is_success());

    // Bounded poll: the player worker applies set_volume asynchronously, so
    // query /api/player/status for up to ~2 s instead of a fixed 50 ms sleep
    // (fragile on slow runners). The strict assertion below is unchanged.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut snap: PlayerSnapshot = client
        .get(format!("{base}/api/player/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    while (snap.volume - 0.5).abs() >= 1e-4 && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        snap = client
            .get(format!("{base}/api/player/status"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    }
    assert!(
        (snap.volume - 0.5).abs() < 1e-4,
        "set_volume(0.5) never reached the player snapshot within 2 s (volume = {})",
        snap.volume
    );

    let reviews: Vec<ReviewQueueItem> = client
        .get(format!("{base}/api/reviews"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].batch_id, "batch-rev");

    let albums: soulcrate_core::AlbumPage = client
        .get(format!("{base}/api/library/albums"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(albums.items.len(), 1);
    assert_eq!(albums.total, 1);

    let genres: Vec<serde_json::Value> = client
        .get(format!("{base}/api/library/genres"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(genres, Vec::<serde_json::Value>::new());

    let res_rev = client
        .post(format!("{base}/api/reviews/{}/resolve", reviews[0].id))
        .json(&serde_json::json!({ "status": "approved", "selected_release_id": 1234 }))
        .send()
        .await
        .unwrap();
    assert!(res_rev.status().is_success());

    let reviews_after: Vec<ReviewQueueItem> = client
        .get(format!("{base}/api/reviews"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reviews_after.len(), 0);

    let downloads: Vec<serde_json::Value> = client
        .get(format!("{base}/api/downloads"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(downloads, Vec::<serde_json::Value>::new());
}

#[tokio::test]
async fn test_websocket_streams_event_bus_messages() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state(db, bus.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws/events"))
        .await
        .unwrap();

    let expected = AppEvent::AlbumAdded {
        album_id: Uuid::new_v4(),
        title: "Mezzanine".to_string(),
        artist: "Massive Attack".to_string(),
    };
    bus.publish(expected.clone());

    let msg = tokio::time::timeout(std::time::Duration::from_secs(2), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    match msg {
        Message::Text(txt) => {
            let received: AppEvent = serde_json::from_str(&txt).unwrap();
            assert_eq!(received, expected);
        }
        other => panic!("expected text WS frame, got {other:?}"),
    }
}

#[tokio::test]
async fn test_library_roots_http_endpoints() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state(db, bus);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });

    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let added: soulcrate_core::LibraryRoot = client
        .post(format!("{base}/api/library/roots"))
        .json(&serde_json::json!({ "root_path": "/nas/musica/", "label": "NAS" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(added.root_path, "/nas/musica");
    assert_eq!(added.label.as_deref(), Some("NAS"));

    let roots: Vec<soulcrate_core::LibraryRoot> = client
        .get(format!("{base}/api/library/roots"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].root_path, "/nas/musica");
    assert!(!roots[0].write_enabled, "new roots must start read-only");
    let enabled: soulcrate_core::LibraryRoot = client
        .put(format!("{base}/api/library/roots/write"))
        .json(&serde_json::json!({ "root_path": "/nas/musica", "write_enabled": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(enabled.write_enabled);

    // Scanning auto-registers the scanned root
    let dir = tempfile::TempDir::new().unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("sample.flac");
    let album_dir = dir.path().join("Artist").join("Album");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::copy(&fixture, album_dir.join("sample.flac")).unwrap();

    let scan: serde_json::Value = client
        .post(format!("{base}/api/library/scan"))
        .json(&serde_json::json!({ "root": dir.path() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(scan["indexed_tracks"], 1);

    let roots_after: Vec<soulcrate_core::LibraryRoot> = client
        .get(format!("{base}/api/library/roots"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(roots_after.len(), 2);
    let scanned_root = soulcrate_core::normalize_library_root(dir.path());
    assert!(
        roots_after.iter().any(|r| r.root_path == scanned_root
            && r.last_scanned_at.is_some()
            && !r.write_enabled)
    );

    let del_res = client
        .delete(format!("{base}/api/library/roots"))
        .json(&serde_json::json!({ "root_path": "/nas/musica" }))
        .send()
        .await
        .unwrap();
    assert_eq!(del_res.status(), reqwest::StatusCode::NO_CONTENT);

    let roots_final: Vec<soulcrate_core::LibraryRoot> = client
        .get(format!("{base}/api/library/roots"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(roots_final.len(), 1);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_library_paged_listing_facets_play_tracks_and_cover_cache() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let now = Utc::now();
    let album_id = Uuid::new_v4();

    let cover_dir = tempfile::TempDir::new().unwrap();
    let cover_path = cover_dir.path().join("cover.png");
    let fixture_cover = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("cover.png");
    std::fs::copy(&fixture_cover, &cover_path).unwrap();

    let album = Album {
        id: album_id,
        album_artist: "Portishead".to_string(),
        title: "Dummy".to_string(),
        normalized_key: normalize_key("Portishead", "Dummy"),
        year: Some(1994),
        release_date: None,
        format: "FLAC".to_string(),
        is_lossless: true,
        total_discs: 1,
        total_tracks: 1,
        total_duration_ms: 300_000,
        root_path: "/music/Portishead/Dummy".to_string(),
        cover_path: Some(cover_path.to_string_lossy().into_owned()),
        cover_hash: None,
        discogs_release_id: None,
        discogs_master_id: None,
        label: None,
        catalog_number: None,
        match_score: None,
        added_at: now,
        updated_at: now,
    };
    let track = Track {
        id: Uuid::new_v4(),
        album_id,
        disc_number: 1,
        track_number: 1,
        title: "Mysterons".to_string(),
        artist: "Portishead".to_string(),
        duration_ms: 300_000,
        file_path: "/music/Portishead/Dummy/01 - Mysterons.flac".to_string(),
        file_size_bytes: 30_000_000,
        file_mtime_unix: 1_700_000_000,
        xxh3_hash: "cover-test-hash".to_string(),
        codec: "flac".to_string(),
        is_lossless: true,
        sample_rate_hz: 44100,
        bit_depth: Some(16),
        bitrate_kbps: None,
        channels: 2,
        has_cover_art: false,
        rg_track_gain_db: None,
        rg_track_peak: None,
        rg_album_gain_db: None,
        rg_album_peak: None,
        play_count: 0,
        last_played_at: None,
        integrity_verified_at: Some(now),
        missing_at: None,
        added_at: now,
        updated_at: now,
    };
    db.upsert_album(
        &album,
        std::slice::from_ref(&track),
        &[Tag {
            name: "Trip Hop".to_string(),
            kind: TagKind::Style,
        }],
    )
    .await
    .unwrap();

    let state = make_test_state(db, bus);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let albums: soulcrate_core::AlbumPage = client
        .get(format!(
            "{base}/api/library/albums?sort=year&direction=desc&limit=10"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(albums.total, 1);
    assert_eq!(albums.items[0].id, album_id);

    let tracks: soulcrate_core::TrackPage = client
        .get(format!("{base}/api/library/tracks?search=Mysterons"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tracks.total, 1);
    assert_eq!(tracks.items[0].title, "Mysterons");
    assert!(
        tracks.items[0]
            .snippet
            .as_deref()
            .unwrap_or_default()
            .contains('⟪')
    );

    let facets: soulcrate_core::LibraryFacets = client
        .get(format!("{base}/api/library/facets"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(facets.years.len(), 1);
    assert_eq!(facets.years[0].year, 1994);
    assert_eq!(facets.formats.len(), 1);

    // Empty selection is rejected before touching the player
    let bad = client
        .post(format!("{base}/api/player/play-tracks"))
        .json(&serde_json::json!({ "track_ids": [Uuid::new_v4()] }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), reqwest::StatusCode::BAD_REQUEST);

    // Cover thumbnail generated with FFmpeg, ETag and 304 revalidation
    let cover_res = client
        .get(format!(
            "{base}/api/library/albums/{album_id}/cover?size=128"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(cover_res.status(), reqwest::StatusCode::OK);
    assert_eq!(
        cover_res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("image/jpeg")
    );
    let etag = cover_res
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    let bytes = cover_res.bytes().await.unwrap();
    assert!(bytes.len() > 100);
    assert_eq!(bytes[0], 0xFF);
    assert_eq!(bytes[1], 0xD8);

    let revalidated = client
        .get(format!(
            "{base}/api/library/albums/{album_id}/cover?size=128"
        ))
        .header("If-None-Match", etag)
        .send()
        .await
        .unwrap();
    assert_eq!(revalidated.status(), reqwest::StatusCode::NOT_MODIFIED);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_library_health_and_reorganize_http_endpoints() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state(db.clone(), bus);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let lib_dir = tempfile::TempDir::new().unwrap();
    let album_dir = lib_dir.path().join("misc").join("album1");
    std::fs::create_dir_all(&album_dir).unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("sample.flac");
    let track_path = album_dir.join("sample.flac");
    std::fs::copy(&fixture, &track_path).unwrap();

    let metadata = LoftyMetadataStore;
    metadata
        .write_track_metadata(
            &track_path,
            &soulcrate_core::EditableTags {
                title: Some("Exit".to_string()),
                artist: Some("A Projection".to_string()),
                album_artist: Some("A Projection".to_string()),
                album: Some("Exit".to_string()),
                year: Some(2015),
                track_number: Some(1),
                disc_number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();

    let scan: serde_json::Value = client
        .post(format!("{base}/api/library/scan"))
        .json(&serde_json::json!({ "root": lib_dir.path() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(scan["indexed_tracks"], 1);

    let health: soulcrate_core::LibraryHealthReport = client
        .get(format!("{base}/api/library/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health.total_albums, 1);
    assert_eq!(health.total_tracks, 1);
    assert_eq!(health.total_incomplete_albums, 1);
    let issues = &health.incomplete_albums[0].issues;
    assert!(issues.iter().any(|i| i == "missing_genre"));
    assert!(issues.iter().any(|i| i == "missing_cover"));
    assert!(issues.iter().any(|i| i == "missing_discogs"));

    let template = "{LibraryRoot}/{AlbumArtist}/{Album}/{Track:02d} - {Title}.{ext}";
    let reorg_req = serde_json::json!({ "root": lib_dir.path(), "path_template": template });
    let preview: soulcrate_core::ReorganizePreview = client
        .post(format!("{base}/api/library/reorganize/preview"))
        .json(&reorg_req)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(preview.changed_files, 1);
    assert_eq!(preview.conflicts, 0);
    let expected_new = lib_dir
        .path()
        .join("A Projection")
        .join("Exit")
        .join("01 - Exit.flac");
    assert_eq!(
        preview.items.iter().find(|i| i.changed).unwrap().new_path,
        expected_new
    );

    // Applying must fail while the library is read-only.
    let safety: serde_json::Value = client
        .get(format!("{base}/api/library/safety"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(safety["write_mode"], "read_only");
    let locked_apply = client
        .post(format!("{base}/api/library/reorganize/apply"))
        .json(&serde_json::json!({ "plan_id": preview.plan_id }))
        .send()
        .await
        .unwrap();
    assert_eq!(locked_apply.status().as_u16(), 422);
    unlock_writes(&client, &base).await;
    let safety: serde_json::Value = client
        .get(format!("{base}/api/library/safety"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(safety["write_mode"], "approval_required");

    // Global unlock is not enough: the root itself must also allow writes.
    let root_blocked = client
        .post(format!("{base}/api/library/reorganize/apply"))
        .json(&serde_json::json!({ "plan_id": preview.plan_id }))
        .send()
        .await
        .unwrap();
    assert_eq!(root_blocked.status().as_u16(), 422);
    enable_root_writes(&client, &base, lib_dir.path()).await;
    let roots: Vec<soulcrate_core::LibraryRoot> = client
        .get(format!("{base}/api/library/roots"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(roots.iter().any(|root| root.write_enabled));

    let apply: soulcrate_core::ReorganizeApplyReport = client
        .post(format!("{base}/api/library/reorganize/apply"))
        .json(&serde_json::json!({ "plan_id": preview.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(apply.moved_files, 1);
    assert_eq!(apply.updated_albums, 1);
    assert!(apply.errors.is_empty(), "errors: {:?}", apply.errors);
    assert!(expected_new.exists());
    assert!(!track_path.exists());

    let undo: soulcrate_core::ReorganizeUndoReport = client
        .post(format!("{base}/api/library/reorganize/undo"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(undo.restored_files, 1);
    assert_eq!(undo.updated_albums, 1);
    assert!(undo.errors.is_empty(), "errors: {:?}", undo.errors);
    assert!(track_path.exists());
    assert!(!expected_new.exists());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_library_autotag_http_preview_and_apply() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/database/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 555,
                "master_id": 550,
                "title": "Test Artist - Test Album",
                "year": "2024"
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/releases/555"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 555,
            "master_id": 550,
            "title": "Test Album",
            "year": 2024,
            "artists": [{ "name": "Test Artist" }],
            "genres": ["Electronic"],
            "styles": ["IDM"],
            "labels": [{ "name": "Warp", "catno": "WAP555" }],
            "tracklist": [
                { "position": "1", "title": "Track One", "duration": "0:01", "type_": "track" }
            ]
        })))
        .mount(&server)
        .await;

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state_with_discogs(db.clone(), bus, server.uri());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();
    unlock_writes(&client, &base).await;

    let lib_dir = tempfile::TempDir::new().unwrap();
    let album_dir = lib_dir.path().join("upload").join("incoming");
    std::fs::create_dir_all(&album_dir).unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("sample.flac");
    let track_path = album_dir.join("sample.flac");
    std::fs::copy(&fixture, &track_path).unwrap();
    LoftyMetadataStore
        .write_track_metadata(
            &track_path,
            &soulcrate_core::EditableTags {
                title: Some("Track One".to_string()),
                artist: Some("Test Artist".to_string()),
                album_artist: Some("Test Artist".to_string()),
                album: Some("Test Album".to_string()),
                year: Some(2024),
                track_number: Some(1),
                disc_number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();

    let scan: serde_json::Value = client
        .post(format!("{base}/api/library/scan"))
        .json(&serde_json::json!({ "root": lib_dir.path() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(scan["indexed_tracks"], 1);
    enable_root_writes(&client, &base, lib_dir.path()).await;
    let album = db.list_albums(None, None, 10, 0).await.unwrap().remove(0);
    let album_id = album.id;

    let preview: soulcrate_core::AutoTagPreviewResponse = client
        .post(format!("{base}/api/library/autotag/preview"))
        .json(&serde_json::json!({ "album_ids": [album_id], "limit": 5 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(preview.items.len(), 1);
    let item = &preview.items[0];
    assert_eq!(item.album_id, album_id);
    assert_eq!(item.status, "auto_accept");
    assert!(item.best_score.unwrap_or(0.0) >= 0.85);
    assert_eq!(item.candidates[0].release_id, 555);

    let plan: soulcrate_core::MutationPlanCreated = client
        .post(format!("{base}/api/library/autotag/plan"))
        .json(&serde_json::json!({
            "assignments": [{ "album_id": album_id, "release_id": 555 }],
            "embed_cover": false,
            "use_style_as_genre": true
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let apply: soulcrate_core::AutoTagApplyReport = client
        .post(format!("{base}/api/library/autotag/apply"))
        .json(&serde_json::json!({ "plan_id": plan.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(apply.applied_albums, 1);
    assert_eq!(apply.applied_files, 1);
    assert!(apply.errors.is_empty(), "errors: {:?}", apply.errors);

    let meta = LoftyMetadataStore.read_track_metadata(&track_path).unwrap();
    assert_eq!(meta.title.as_deref(), Some("Track One"));
    assert_eq!(meta.genre.as_deref(), Some("IDM"));
    assert_eq!(meta.discogs_release_id, Some(555));

    let updated = db.get_album(album_id).await.unwrap().unwrap();
    assert_eq!(updated.album.discogs_release_id, Some(555));
}
