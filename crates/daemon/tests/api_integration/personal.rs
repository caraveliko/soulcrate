use chrono::Utc;
use pretty_assertions::assert_eq;
use soulcrate_core::{
    Album, AppEvent, EventBus, LibraryDashboard, LibraryRepository, PlaybackState, Playlist,
    PlaylistWithTracks, Tag, TagKind, Track, TrackPage, TrackQuery, normalize_key,
};
use soulcrate_daemon::build_router;
use soulcrate_db::SqliteDb;
use soulcrate_library::spawn_play_tracker;
use std::sync::Arc;
use tokio::net::TcpListener;
use uuid::Uuid;

use crate::common::*;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_personal_library_http_api() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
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
        total_tracks: 3,
        total_duration_ms: 900_000,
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
    let make_track = |num: i32, title: &str, hash: &str| Track {
        id: Uuid::new_v4(),
        album_id,
        disc_number: 1,
        track_number: num,
        title: title.to_string(),
        artist: "Portishead".to_string(),
        duration_ms: 300_000,
        file_path: format!("/music/Portishead/Dummy/1-{num:02} - {title}.flac"),
        file_size_bytes: 30_000_000,
        file_mtime_unix: 1_700_000_000,
        xxh3_hash: hash.to_string(),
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
    let t1 = make_track(1, "Mysterons", "h-p4-1");
    let t2 = make_track(2, "Sour Times", "h-p4-2");
    let t3 = make_track(3, "Angel", "h-p4-3");
    db.upsert_album(
        &album,
        &[t1.clone(), t2.clone(), t3.clone()],
        &[Tag {
            name: "Trip Hop".to_string(),
            kind: TagKind::Style,
        }],
    )
    .await
    .unwrap();

    let state = make_test_state(db.clone(), bus.clone());
    let tracker_repo: Arc<dyn LibraryRepository> = Arc::new(db.clone());
    let _tracker = spawn_play_tracker(&bus, tracker_repo, state.player.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    // Play tracking: a new track start increments play_count and history once.
    bus.publish(AppEvent::PlaybackStateChanged {
        state: PlaybackState::Playing,
        current_track_id: Some(t1.id),
    });
    let mut attempts = 0;
    loop {
        let page = db.list_tracks_page(&TrackQuery::default()).await.unwrap();
        if page
            .items
            .iter()
            .any(|track| track.id == t1.id && track.play_count == 1)
        {
            break;
        }
        attempts += 1;
        assert!(attempts < 100, "play tracking did not register");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    // Pause/resume the same track must not double-count; a new track does.
    bus.publish(AppEvent::PlaybackStateChanged {
        state: PlaybackState::Paused,
        current_track_id: Some(t1.id),
    });
    bus.publish(AppEvent::PlaybackStateChanged {
        state: PlaybackState::Playing,
        current_track_id: Some(t1.id),
    });
    bus.publish(AppEvent::PlaybackStateChanged {
        state: PlaybackState::Playing,
        current_track_id: Some(t2.id),
    });
    let mut attempts = 0;
    loop {
        let page = db.list_tracks_page(&TrackQuery::default()).await.unwrap();
        let t1_count = page
            .items
            .iter()
            .find(|track| track.id == t1.id)
            .map_or(0, |track| track.play_count);
        let t2_count = page
            .items
            .iter()
            .find(|track| track.id == t2.id)
            .map_or(0, |track| track.play_count);
        if t1_count == 1 && t2_count == 1 {
            break;
        }
        assert_eq!(t1_count, 1, "same track should not be counted twice");
        attempts += 1;
        assert!(attempts < 100, "second track play was not registered");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    // Favorites and ratings through HTTP.
    let fav_resp = client
        .post(format!("{base}/api/library/favorites"))
        .json(&serde_json::json!({
            "item_type": "track",
            "item_id": t1.id,
            "favorite": true
        }))
        .send()
        .await
        .unwrap();
    assert!(fav_resp.status().is_success());
    let rating_resp = client
        .post(format!("{base}/api/library/ratings"))
        .json(&serde_json::json!({
            "item_type": "track",
            "item_id": t1.id,
            "rating": 5
        }))
        .send()
        .await
        .unwrap();
    assert!(rating_resp.status().is_success());

    let favorites: TrackPage = client
        .get(format!("{base}/api/library/tracks?favorites_only=true"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(favorites.total, 1);
    assert_eq!(favorites.items[0].id, t1.id);
    assert!(favorites.items[0].favorite);
    assert_eq!(favorites.items[0].rating, Some(5));

    let dashboard: LibraryDashboard = client
        .get(format!("{base}/api/library/dashboard"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(dashboard.total_albums, 1);
    assert_eq!(dashboard.total_tracks, 3);
    assert_eq!(dashboard.total_plays, 2);
    assert_eq!(dashboard.lossless_albums, 1);
    assert_eq!(dashboard.lossy_albums, 0);
    assert_eq!(dashboard.added_last_30_days, 1);
    assert_eq!(dashboard.top_played.len(), 2);
    assert_eq!(dashboard.decades.len(), 1);
    assert_eq!(dashboard.decades[0].decade, 1990);

    // Static and smart playlists through HTTP.
    let created: Playlist = client
        .post(format!("{base}/api/library/playlists"))
        .json(&serde_json::json!({
            "name": "Favoritas",
            "description": "Mixtape",
            "kind": "static"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created.track_count, 0);

    let added: PlaylistWithTracks = client
        .post(format!(
            "{base}/api/library/playlists/{}/tracks",
            created.id
        ))
        .json(&serde_json::json!({ "track_ids": [t1.id, t2.id] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(added.total, 2);
    assert_eq!(added.items[0].id, t1.id);

    let fetched: PlaylistWithTracks = client
        .get(format!("{base}/api/library/playlists/{}", created.id))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(fetched.total, 2);

    let list: Vec<Playlist> = client
        .get(format!("{base}/api/library/playlists"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].track_count, 2);

    let removed: PlaylistWithTracks = client
        .delete(format!(
            "{base}/api/library/playlists/{}/tracks/{}",
            created.id, t2.id
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(removed.total, 1);
    assert_eq!(removed.items[0].id, t1.id);

    let smart: Playlist = client
        .post(format!("{base}/api/library/playlists"))
        .json(&serde_json::json!({
            "name": "Top valoradas",
            "kind": "smart",
            "filter": {
                "min_rating": 5,
                "sort": "title",
                "direction": "asc",
                "limit": 10,
                "offset": 0
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(smart.track_count, 1);
    let smart_detail: PlaylistWithTracks = client
        .get(format!("{base}/api/library/playlists/{}", smart.id))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(smart_detail.total, 1);
    assert_eq!(smart_detail.items[0].id, t1.id);

    let del_resp = client
        .delete(format!("{base}/api/library/playlists/{}", created.id))
        .send()
        .await
        .unwrap();
    assert!(del_resp.status().is_success());

    // Queue persistence and enqueue (append / play next).
    let play_resp = client
        .post(format!("{base}/api/player/play-album"))
        .json(&serde_json::json!({ "album_id": album_id, "start_index": 0 }))
        .send()
        .await
        .unwrap();
    assert!(play_resp.status().is_success());
    let (queue, index) = db.load_player_queue().await.unwrap();
    assert_eq!(queue, vec![t1.id, t2.id, t3.id]);
    assert_eq!(index, 0);

    let enqueue_resp = client
        .post(format!("{base}/api/player/enqueue"))
        .json(&serde_json::json!({ "track_ids": [t1.id], "play_next": false }))
        .send()
        .await
        .unwrap();
    assert!(enqueue_resp.status().is_success());
    let (queue, _) = db.load_player_queue().await.unwrap();
    assert_eq!(queue, vec![t1.id, t2.id, t3.id, t1.id]);

    let next_resp = client
        .post(format!("{base}/api/player/enqueue"))
        .json(&serde_json::json!({ "track_ids": [t2.id], "play_next": true }))
        .send()
        .await
        .unwrap();
    assert!(next_resp.status().is_success());
    let (queue, index) = db.load_player_queue().await.unwrap();
    assert_eq!(queue, vec![t1.id, t2.id, t2.id, t3.id, t1.id]);
    assert_eq!(index, 0);
}
