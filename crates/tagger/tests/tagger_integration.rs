#![allow(clippy::unwrap_used, clippy::expect_used)]

use pretty_assertions::assert_eq;
use soulcrate_core::{
    AppEvent, DiscogsClient, DiscogsRelease, DiscogsSearchQuery, DiscogsTrack, EventBus,
    LocalAlbumFingerprint, LocalTrackFingerprint, MatchDecision, MetadataStore, ReleaseMatcher,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::LoftyMetadataStore;
use soulcrate_tagger::{AutoTagger, DefaultReleaseMatcher, DiscogsConfig, DiscogsHttpClient};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

fn copy_fixture(name: &str, dest_dir: &Path) -> PathBuf {
    let src = fixtures_dir().join(name);
    let dst = dest_dir.join(name);
    std::fs::copy(&src, &dst).unwrap();
    dst
}

fn make_release(
    id: u64,
    artist: &str,
    title: &str,
    tracks: Vec<(&str, Option<u64>)>,
) -> DiscogsRelease {
    DiscogsRelease {
        release_id: id,
        master_id: Some(id * 10),
        artist: artist.to_string(),
        title: title.to_string(),
        year: Some(1997),
        genres: vec!["Electronic".to_string()],
        styles: vec!["Trip Hop".to_string()],
        label: Some("Warp".to_string()),
        catalog_number: Some("WAP001".to_string()),
        country: Some("UK".to_string()),
        format: Some("CD, Album".to_string()),
        barcode: None,
        cover_url: None,
        cover_urls: vec![],
        tracklist: tracks
            .into_iter()
            .enumerate()
            .map(|(i, (t, d))| DiscogsTrack {
                position: (i + 1).to_string(),
                title: t.to_string(),
                artist: None,
                composer: None,
                mix_artist: None,
                duration_ms: d,
            })
            .collect(),
    }
}

#[test]
fn test_scoring_engine_exact_fuzzy_and_low_score_top5() {
    let matcher = DefaultReleaseMatcher;

    let local = LocalAlbumFingerprint {
        artist: "The Beatles".to_string(),
        album: "Abbey Road (Remastered)".to_string(),
        tracks: vec![
            LocalTrackFingerprint {
                title: "Come Together".to_string(),
                duration_ms: 259_000,
            },
            LocalTrackFingerprint {
                title: "Something".to_string(),
                duration_ms: 182_000,
            },
        ],
    };

    // 1. Fuzzy match within ±3s tolerance -> AutoAccept (>= 0.85)
    let good = make_release(
        100,
        "Beatles",
        "Abbey Road",
        vec![
            ("Come Together", Some(261_000)),
            ("Something", Some(180_500)),
        ],
    );
    match matcher.rank_candidates(&local, &[good]) {
        MatchDecision::AutoAccept(c) => {
            assert!(
                c.breakdown.total >= 0.85,
                "expected >= 0.85, got {}",
                c.breakdown.total
            );
        }
        other => panic!("expected AutoAccept, got {other:?}"),
    }

    // 2. 6 poor candidates -> NeedsManualReview with top 5 sorted descending
    let poor_candidates: Vec<DiscogsRelease> = (1..=6)
        .map(|i| {
            make_release(
                i,
                "Completely Different Artist",
                &format!("Unrelated Album {i}"),
                vec![("Other", Some(90_000))],
            )
        })
        .collect();

    match matcher.rank_candidates(&local, &poor_candidates) {
        MatchDecision::NeedsManualReview {
            best_score,
            top_candidates,
        } => {
            assert!(best_score < 0.85);
            assert_eq!(top_candidates.len(), 5);
            for w in top_candidates.windows(2) {
                assert!(w[0].breakdown.total >= w[1].breakdown.total);
            }
        }
        other => panic!("expected NeedsManualReview, got {other:?}"),
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_discogs_client_sqlite_cache_and_v2_parsing() {
    let server = MockServer::start().await;
    let db = SqliteDb::connect_in_memory().await.unwrap();

    Mock::given(method("GET"))
        .and(path("/database/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 12345,
                "master_id": 999,
                "title": "Portishead - Dummy",
                "year": "1994",
                "thumb": "https://example.com/thumb.jpg"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/releases/12345"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 12345,
            "master_id": 999,
            "title": "Dummy",
            "year": 1994,
            "country": "UK",
            "artists": [{ "name": "Portishead (2)" }],
            "genres": ["Electronic"],
            "styles": ["Trip Hop"],
            "labels": [{ "name": "Go! Discs", "catno": "none" }],
            "formats": [{ "name": "CD", "descriptions": ["Album"] }],
            "identifiers": [{ "type": "Barcode", "value": "042282852229" }],
            "images": [{ "type": "primary", "uri": format!("{}/cover.png", server.uri()) }],
            "tracklist": [
                {
                    "position": "1",
                    "title": "Mysterons",
                    "duration": "5:02",
                    "type_": "track",
                    "artists": [
                        { "name": "Portishead (2)", "anv": "Portishead", "join": "feat." },
                        { "name": "Beth Gibbons (3)" }
                    ],
                    "extraartists": [
                        { "name": "Geoff Barrow (2)", "role": "Written-By" },
                        { "name": "Adrian Utley (4)", "role": "Remix" }
                    ]
                },
                { "position": "2", "title": "Sour Times", "duration": "4:11", "type_": "track" }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = DiscogsHttpClient::new(
        DiscogsConfig {
            base_url: server.uri(),
            token: Some("test-token".to_string()),
            user_agent: "SoulCrateTest/0.1".to_string(),
            requests_per_minute: 60,
        },
        db,
    )
    .unwrap();

    let q = DiscogsSearchQuery {
        artist: "Portishead".to_string(),
        album: "Dummy".to_string(),
        year: Some(1994),
    };

    // First call hits mock server, second hits SQLite discogs_cache
    let res1 = client.search_releases(&q).await.unwrap();
    let res2 = client.search_releases(&q).await.unwrap();
    assert_eq!(res1, res2);
    assert_eq!(res1[0].release_id, 12345);

    let release_a = client.get_release(12345).await.unwrap();
    let release_b = client.get_release(12345).await.unwrap();
    assert_eq!(release_a, release_b);
    assert_eq!(release_a.artist, "Portishead");
    assert_eq!(release_a.country.as_deref(), Some("UK"));
    assert_eq!(release_a.format.as_deref(), Some("CD, Album"));
    assert_eq!(release_a.catalog_number, None);
    assert_eq!(release_a.barcode.as_deref(), Some("042282852229"));
    assert_eq!(release_a.tracklist.len(), 2);
    assert_eq!(
        release_a.tracklist[0].artist.as_deref(),
        Some("Portishead feat. Beth Gibbons")
    );
    assert_eq!(
        release_a.tracklist[0].composer.as_deref(),
        Some("Geoff Barrow")
    );
    assert_eq!(
        release_a.tracklist[0].mix_artist.as_deref(),
        Some("Adrian Utley")
    );
    assert_eq!(release_a.tracklist[0].duration_ms, Some(302_000));

    let patches = soulcrate_tagger::build_release_patches(
        &release_a,
        &[PathBuf::from("/tmp/01.flac"), PathBuf::from("/tmp/02.flac")],
        true,
    );
    assert_eq!(patches.len(), 2);
    assert_eq!(
        patches[0].1.get("GENRE").map(String::as_str),
        Some("Trip Hop")
    );
    assert_eq!(
        patches[0].1.get("COMPOSER").map(String::as_str),
        Some("Geoff Barrow")
    );
    assert_eq!(
        patches[0].1.get("BARCODE").map(String::as_str),
        Some("042282852229")
    );
}

#[tokio::test]
async fn test_rate_limiter_enforces_quota() {
    let server = MockServer::start().await;
    let db = SqliteDb::connect_in_memory().await.unwrap();

    for id in [1_u64, 2, 3] {
        Mock::given(method("GET"))
            .and(path(format!("/releases/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": id,
                "title": format!("Album {id}"),
                "artists": [{ "name": "Artist" }],
                "tracklist": []
            })))
            .mount(&server)
            .await;
    }

    // 180 req/min => 1 req every 333ms after burst=1
    let client = DiscogsHttpClient::with_burst_for_test(
        DiscogsConfig {
            base_url: server.uri(),
            token: None,
            user_agent: "SoulCrateTest/0.1".to_string(),
            requests_per_minute: 180,
        },
        db,
        1,
    )
    .unwrap();

    let start = Instant::now();
    for id in [1_u64, 2, 3] {
        client.get_release(id).await.unwrap();
    }
    let elapsed = start.elapsed();
    assert!(
        elapsed >= Duration::from_millis(550),
        "rate limiter did not throttle 3 uncached requests: elapsed={elapsed:?}"
    );
}

#[tokio::test]
async fn test_auto_tagger_applies_tags_and_cover_when_score_ge_085() {
    let server = MockServer::start().await;
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let mut rx = bus.subscribe();

    let cover_bytes = std::fs::read(fixtures_dir().join("cover.png")).unwrap();

    Mock::given(method("GET"))
        .and(path("/database/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 777,
                "master_id": 888,
                "title": "Test Artist - Test Album",
                "year": "2024"
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/releases/777"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 777,
            "master_id": 888,
            "title": "Test Album",
            "year": 2024,
            "country": "Germany",
            "artists": [{ "name": "Test Artist" }],
            "genres": ["Electronic"],
            "styles": ["Ambient"],
            "labels": [{ "name": "Test Records", "catno": "TR-777" }],
            "formats": [{ "name": "Vinyl", "descriptions": ["LP", "Album"] }],
            "images": [{ "type": "primary", "uri": format!("{}/cover.png", server.uri()) }],
            "tracklist": [
                { "position": "2-01", "title": "Track One (Discogs)", "duration": "0:01", "type_": "track", "artists": [{ "name": "Guest Artist" }] }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cover.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(cover_bytes),
        )
        .mount(&server)
        .await;

    let dir = TempDir::new().unwrap();
    let flac = copy_fixture("sample.flac", dir.path());

    let client: Arc<dyn DiscogsClient> = Arc::new(
        DiscogsHttpClient::new(
            DiscogsConfig {
                base_url: server.uri(),
                token: None,
                user_agent: "SoulCrateTest/0.1".to_string(),
                requests_per_minute: 60,
            },
            db.clone(),
        )
        .unwrap(),
    );
    let matcher: Arc<dyn ReleaseMatcher> = Arc::new(DefaultReleaseMatcher);
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);

    let tagger = AutoTagger::new(client, matcher, metadata.clone(), db, bus);
    let decision = tagger
        .process_staging_album("batch-ok", dir.path())
        .await
        .unwrap();

    assert!(matches!(decision, MatchDecision::AutoAccept(_)));

    let updated = metadata.read_track_metadata(&flac).unwrap();
    assert_eq!(updated.title.as_deref(), Some("Track One (Discogs)"));
    assert_eq!(updated.artist.as_deref(), Some("Guest Artist"));
    assert_eq!(updated.album_artist.as_deref(), Some("Test Artist"));
    assert_eq!(updated.genre.as_deref(), Some("Ambient"));
    assert_eq!(updated.style.as_deref(), Some("Ambient"));
    assert_eq!(updated.country.as_deref(), Some("Germany"));
    assert_eq!(updated.discogs_release_id, Some(777));
    assert_eq!(updated.discogs_format.as_deref(), Some("Vinyl, LP, Album"));
    assert_eq!(updated.disc_number, Some(2));
    assert_eq!(updated.track_number, Some(1));
    assert_eq!(updated.label.as_deref(), Some("Test Records"));
    assert!(updated.has_cover_art);

    let mut saw_matched = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(
            ev,
            AppEvent::AlbumMatched {
                discogs_release_id: 777,
                ..
            }
        ) {
            saw_matched = true;
        }
    }
    assert!(saw_matched, "expected AppEvent::AlbumMatched");
}

#[tokio::test]
async fn test_auto_tagger_enqueues_manual_review_when_score_lt_085() {
    let server = MockServer::start().await;
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let mut rx = bus.subscribe();

    let results: Vec<_> = (1..=6)
        .map(|i| {
            serde_json::json!({
                "id": i,
                "title": format!("Wrong Artist - Wrong Album {i}"),
                "year": "1999"
            })
        })
        .collect();

    Mock::given(method("GET"))
        .and(path("/database/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": results
        })))
        .mount(&server)
        .await;

    for i in 1_u64..=6 {
        Mock::given(method("GET"))
            .and(path(format!("/releases/{i}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": i,
                "title": format!("Wrong Album {i}"),
                "year": 1999,
                "artists": [{ "name": "Wrong Artist" }],
                "tracklist": [
                    { "position": "1", "title": "A", "duration": "4:00", "type_": "track" },
                    { "position": "2", "title": "B", "duration": "4:00", "type_": "track" },
                    { "position": "3", "title": "C", "duration": "4:00", "type_": "track" },
                    { "position": "4", "title": "D", "duration": "4:00", "type_": "track" }
                ]
            })))
            .mount(&server)
            .await;
    }

    let dir = TempDir::new().unwrap();
    copy_fixture("sample.flac", dir.path());

    let client: Arc<dyn DiscogsClient> = Arc::new(
        DiscogsHttpClient::new(
            DiscogsConfig {
                base_url: server.uri(),
                token: None,
                user_agent: "SoulCrateTest/0.1".to_string(),
                requests_per_minute: 60,
            },
            db.clone(),
        )
        .unwrap(),
    );
    let matcher: Arc<dyn ReleaseMatcher> = Arc::new(DefaultReleaseMatcher);
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);

    let tagger = AutoTagger::new(client, matcher, metadata, db.clone(), bus);
    let decision = tagger
        .process_staging_album("batch-low", dir.path())
        .await
        .unwrap();

    match decision {
        MatchDecision::NeedsManualReview {
            best_score,
            top_candidates,
        } => {
            assert!(best_score < 0.85);
            assert_eq!(top_candidates.len(), 5);
        }
        other => panic!("expected NeedsManualReview, got {other:?}"),
    }

    let pending = db.list_pending_reviews().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].batch_id, "batch-low");

    let mut saw_review = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(
            ev,
            AppEvent::ReviewRequired {
                candidate_count: 5,
                ..
            }
        ) {
            saw_review = true;
        }
    }
    assert!(saw_review, "expected AppEvent::ReviewRequired");
}
