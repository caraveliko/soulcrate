#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::Utc;
use pretty_assertions::assert_eq;
use soulcrate_converter::FfmpegConverter;
use soulcrate_core::{
    AppEvent, AudioConverter, DiscogsClient, DownloadRecord, DownloadStatus, DuplicatePolicy,
    EventBus, FileOrganizer, ImportOutcome, LibraryRepository, LibraryRoot, LibraryWriteMode,
    LossyToLosslessPolicy, MetadataStore, PipelineConfig, PipelineOutcome, ReleaseMatcher,
    ReviewQueueItem, normalize_library_root,
};
use soulcrate_daemon::{DownloadPipelineService, PipelineOrchestrator};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LIBRARY_WRITE_MODE_KEY, LibraryOrganizer, LoftyMetadataStore};
use soulcrate_tagger::{AutoTagger, DefaultReleaseMatcher, DiscogsConfig, DiscogsHttpClient};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_full_pipeline_staging_cue_split_discogs_import_fts5() {
    let server = MockServer::start().await;
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let mut rx = bus.subscribe();

    let cover_bytes = std::fs::read(fixtures_dir().join("cover.png")).unwrap();

    Mock::given(method("GET"))
        .and(path("/database/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 9001,
                "master_id": 9000,
                "title": "Test Artist - Split Album",
                "year": "2024"
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/releases/9001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 9001,
            "master_id": 9000,
            "title": "Split Album",
            "year": 2024,
            "artists": [{ "name": "Test Artist" }],
            "genres": ["Electronic"],
            "styles": ["IDM"],
            "labels": [{ "name": "Warp", "catno": "WAP9001" }],
            "images": [{ "type": "primary", "uri": format!("{}/cover.png", server.uri()) }],
            "tracklist": [
                { "position": "1", "title": "First Half", "duration": "0:01", "type_": "track" },
                { "position": "2", "title": "Second Half", "duration": "0:01", "type_": "track" }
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

    let staging_dir = TempDir::new().unwrap();
    let library_dir = TempDir::new().unwrap();

    // Sacred-library gates (LOTE N6): honest setup — the destination root must
    // be registered with write enabled and the global write mode unlocked.
    let gate_now = Utc::now();
    db.upsert_library_root(&LibraryRoot {
        root_path: normalize_library_root(library_dir.path()),
        label: None,
        scan_enabled: true,
        write_enabled: true,
        last_scanned_at: None,
        created_at: gate_now,
        updated_at: gate_now,
    })
    .await
    .unwrap();
    db.set_app_setting(
        LIBRARY_WRITE_MODE_KEY,
        LibraryWriteMode::ApprovalRequired.as_str(),
    )
    .await
    .unwrap();

    // Generate 2-second FLAC + CUE in staging
    let image_flac = staging_dir.path().join("image.flac");
    let cue_path = staging_dir.path().join("image.cue");
    let status = tokio::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2:sample_rate=44100",
            "-ac",
            "2",
            "-sample_fmt",
            "s16",
        ])
        .arg(&image_flac)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .unwrap();
    assert!(status.success());

    std::fs::write(
        &cue_path,
        r#"
PERFORMER "Test Artist"
TITLE "Split Album"
FILE "image.flac" WAVE
  TRACK 01 AUDIO
    TITLE "First Half"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Second Half"
    INDEX 01 00:01:00
"#,
    )
    .unwrap();

    let repo: Arc<dyn LibraryRepository> = Arc::new(db.clone());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let converter: Arc<dyn AudioConverter> = Arc::new(FfmpegConverter::new(bus.clone()));
    let organizer: Arc<dyn FileOrganizer> = Arc::new(LibraryOrganizer::new(
        repo.clone(),
        metadata.clone(),
        bus.clone(),
    ));
    let discogs: Arc<dyn DiscogsClient> = Arc::new(
        DiscogsHttpClient::new(
            DiscogsConfig {
                base_url: server.uri(),
                token: None,
                user_agent: "SoulCrateE2E/0.1".to_string(),
                requests_per_minute: 60,
            },
            db.clone(),
        )
        .unwrap(),
    );
    let matcher: Arc<dyn ReleaseMatcher> = Arc::new(DefaultReleaseMatcher);
    let tagger = Arc::new(AutoTagger::new(
        discogs,
        matcher,
        metadata,
        db.clone(),
        bus.clone(),
    ));

    let orchestrator = PipelineOrchestrator::new(db.clone(), converter, tagger, organizer);
    let config = PipelineConfig {
        library_root: library_dir.path().to_path_buf(),
        path_template: "{LibraryRoot}/{AlbumArtist}/[{Year}] {Album} [{Format}]/{Disc}-{Track:02d} - {Title}.{ext}".to_string(),
        duplicate_policy: DuplicatePolicy::ReplaceLossyWithLossless,
        conversion_profile: None,
        lossy_to_lossless_policy: LossyToLosslessPolicy::Block,
    };

    let outcome = orchestrator
        .process_batch(
            "batch-e2e",
            staging_dir.path(),
            &config,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    match outcome {
        PipelineOutcome::Imported(ImportOutcome::Imported { track_count, .. }) => {
            assert_eq!(track_count, 2);
        }
        other => panic!("expected Imported(2), got {other:?}"),
    }

    let hits = db.search_fts("Split Album", 10, 0).await.unwrap();
    assert_eq!(hits.len(), 2);

    let mut saw_split = false;
    let mut saw_matched = false;
    let mut saw_added = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            AppEvent::CueSplitCompleted { .. } => saw_split = true,
            AppEvent::AlbumMatched { .. } => saw_matched = true,
            AppEvent::AlbumAdded { .. } => saw_added = true,
            _ => {}
        }
    }
    assert!(saw_split && saw_matched && saw_added);
}

async fn generate_sine_flac(path: &Path, freq: u32, seconds: u32) {
    let status = tokio::process::Command::new("ffmpeg")
        .args(["-y", "-f", "lavfi", "-i"])
        .arg(format!(
            "sine=frequency={freq}:duration={seconds}:sample_rate=44100"
        ))
        .args(["-ac", "2", "-sample_fmt", "s16"])
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .unwrap();
    assert!(
        status.success(),
        "ffmpeg failed to generate {}",
        path.display()
    );
}

fn staged_download_record(batch_id: &str, staging_path: &Path) -> DownloadRecord {
    let now = Utc::now();
    let size = std::fs::metadata(staging_path).map_or(0, |m| m.len());
    let file_name = staging_path.file_name().map_or_else(
        || "file.bin".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    DownloadRecord {
        id: Uuid::new_v4(),
        batch_id: Some(batch_id.to_string()),
        soulseek_username: "peer".to_string(),
        remote_path: format!("@@peer/{batch_id}/{file_name}"),
        staging_path: Some(staging_path.to_string_lossy().into_owned()),
        total_bytes: i64::try_from(size).unwrap_or(0),
        downloaded_bytes: i64::try_from(size).unwrap_or(0),
        resume_offset_bytes: 0,
        status: DownloadStatus::Staging,
        priority: 0,
        retry_count: 0,
        max_retries: 5,
        next_retry_at: None,
        error_message: None,
        conversion_profile: None,
        album_id: None,
        created_at: now,
        updated_at: now,
    }
}

async fn wait_download_status(db: &SqliteDb, id: Uuid, expected: DownloadStatus) -> DownloadRecord {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(Some(record)) = db.get_download(id).await
            && record.status == expected
        {
            return record;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for download status {expected:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_download_pipeline_service_imports_staged_and_reviewed_batches() {
    let server = MockServer::start().await;
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);

    let cover_bytes = std::fs::read(fixtures_dir().join("cover.png")).unwrap();
    Mock::given(method("GET"))
        .and(path("/database/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 9001,
                "master_id": 9000,
                "title": "Test Artist - Split Album",
                "year": "2024"
            }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/releases/9001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 9001,
            "master_id": 9000,
            "title": "Split Album",
            "year": 2024,
            "artists": [{ "name": "Test Artist" }],
            "genres": ["Electronic"],
            "styles": ["IDM"],
            "labels": [{ "name": "Warp", "catno": "WAP9001" }],
            "images": [{ "type": "primary", "uri": format!("{}/cover.png", server.uri()) }],
            "tracklist": [
                { "position": "1", "title": "First Half", "duration": "0:01", "type_": "track" },
                { "position": "2", "title": "Second Half", "duration": "0:01", "type_": "track" }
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
    Mock::given(method("GET"))
        .and(path("/releases/9002"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 9002,
            "title": "Review Album",
            "year": 2023,
            "artists": [{ "name": "Other Artist" }],
            "genres": ["Ambient"],
            "styles": ["Ambient"],
            "labels": [{ "name": "Label", "catno": "CAT2" }],
            "tracklist": [
                { "position": "1", "title": "Alpha", "duration": "0:01", "type_": "track" },
                { "position": "2", "title": "Beta", "duration": "0:01", "type_": "track" }
            ]
        })))
        .mount(&server)
        .await;

    let staging_root = TempDir::new().unwrap();
    let library_dir = TempDir::new().unwrap();
    let now = Utc::now();
    db.upsert_library_root(&LibraryRoot {
        root_path: normalize_library_root(library_dir.path()),
        label: None,
        scan_enabled: true,
        write_enabled: true,
        last_scanned_at: None,
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    // Sacred-library gates (LOTE N6): unlock the global write mode too.
    db.set_app_setting(
        LIBRARY_WRITE_MODE_KEY,
        LibraryWriteMode::ApprovalRequired.as_str(),
    )
    .await
    .unwrap();

    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let discogs: Arc<dyn DiscogsClient> = Arc::new(
        DiscogsHttpClient::new(
            DiscogsConfig {
                base_url: server.uri(),
                token: None,
                user_agent: "SoulCrateE2E/0.1".to_string(),
                requests_per_minute: 60,
            },
            db.clone(),
        )
        .unwrap(),
    );
    let tagger = Arc::new(AutoTagger::new(
        discogs,
        Arc::new(DefaultReleaseMatcher),
        metadata,
        db.clone(),
        bus.clone(),
    ));
    let service = Arc::new(DownloadPipelineService::new(
        db.clone(),
        bus.clone(),
        tagger,
        staging_root.path().to_path_buf(),
    ));

    // 1) Automatic processing of a staged FLAC+CUE batch.
    let auto_dir = staging_root.path().join("peer").join("Album");
    std::fs::create_dir_all(&auto_dir).unwrap();
    let image_flac = auto_dir.join("image.flac");
    let cue_path = auto_dir.join("image.cue");
    generate_sine_flac(&image_flac, 440, 2).await;
    std::fs::write(
        &cue_path,
        r#"
PERFORMER "Test Artist"
TITLE "Split Album"
FILE "image.flac" WAVE
  TRACK 01 AUDIO
    TITLE "First Half"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Second Half"
    INDEX 01 00:01:00
"#,
    )
    .unwrap();
    let auto_record = staged_download_record("batch-auto", &image_flac);
    let auto_id = auto_record.id;
    db.upsert_download(&auto_record).await.unwrap();

    assert_eq!(service.scan_pending_batches().await.unwrap(), 1);
    wait_download_status(&db, auto_id, DownloadStatus::Completed).await;
    let hits = db.search_fts("Split Album", 10, 0).await.unwrap();
    assert_eq!(hits.len(), 2, "auto-imported album should be searchable");
    assert!(
        !staging_root
            .path()
            .join(".soulcrate-batches")
            .join("batch-auto")
            .exists(),
        "batch directory should be cleaned after import"
    );

    // 2) Manual review approval continues the pipeline with the selected release.
    let review_dir = staging_root.path().join("peer").join("ReviewAlbum");
    std::fs::create_dir_all(&review_dir).unwrap();
    let review_track_one = review_dir.join("01 - Track.flac");
    let review_track_two = review_dir.join("02 - Track.flac");
    generate_sine_flac(&review_track_one, 550, 1).await;
    generate_sine_flac(&review_track_two, 660, 1).await;
    let mut review_record = staged_download_record("batch-review", &review_track_one);
    review_record.status = DownloadStatus::NeedsReview;
    let review_download_id = review_record.id;
    db.upsert_download(&review_record).await.unwrap();
    let review_id = Uuid::new_v4();
    db.enqueue_review(&ReviewQueueItem {
        id: review_id,
        batch_id: "batch-review".to_string(),
        staging_dir: review_dir.to_string_lossy().into_owned(),
        detected_artist: Some("Other Artist".to_string()),
        detected_album: Some("Review Album".to_string()),
        track_count: 2,
        best_score: 0.7,
        candidates_json: "[]".to_string(),
        status: "pending".to_string(),
        selected_release_id: None,
        created_at: Utc::now(),
        resolved_at: None,
    })
    .await
    .unwrap();

    service
        .resolve_review(review_id, "approved", Some(9002))
        .await
        .unwrap();
    wait_download_status(&db, review_download_id, DownloadStatus::Completed).await;
    let hits = db.search_fts("Review Album", 10, 0).await.unwrap();
    assert_eq!(
        hits.len(),
        2,
        "reviewed album should be imported after approval"
    );

    // 3) Rejecting a review fails the batch's pending downloads.
    let mut rejected_record = staged_download_record("batch-reject", &review_track_one);
    rejected_record.status = DownloadStatus::NeedsReview;
    let rejected_download_id = rejected_record.id;
    db.upsert_download(&rejected_record).await.unwrap();
    let rejected_review_id = Uuid::new_v4();
    db.enqueue_review(&ReviewQueueItem {
        id: rejected_review_id,
        batch_id: "batch-reject".to_string(),
        staging_dir: "/nonexistent".to_string(),
        detected_artist: None,
        detected_album: None,
        track_count: 2,
        best_score: 0.5,
        candidates_json: "[]".to_string(),
        status: "pending".to_string(),
        selected_release_id: None,
        created_at: Utc::now(),
        resolved_at: None,
    })
    .await
    .unwrap();
    service
        .resolve_review(rejected_review_id, "rejected", None)
        .await
        .unwrap();
    let rejected = db
        .get_download(rejected_download_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rejected.status, DownloadStatus::Failed);
    assert_eq!(
        rejected.error_message.as_deref(),
        Some("Revisión manual rechazada")
    );
}

fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                has_files(&path)
            } else {
                true
            }
        })
    })
}

/// Mounts the Discogs search/release and cover-art mocks (same payloads as the
/// happy-path tests) so a batch auto-accepts and reaches the import gate.
async fn mount_split_album_mocks(server: &MockServer, cover_bytes: Vec<u8>) {
    Mock::given(method("GET"))
        .and(path("/database/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 9001,
                "master_id": 9000,
                "title": "Test Artist - Split Album",
                "year": "2024"
            }]
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/releases/9001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 9001,
            "master_id": 9000,
            "title": "Split Album",
            "year": 2024,
            "artists": [{ "name": "Test Artist" }],
            "genres": ["Electronic"],
            "styles": ["IDM"],
            "labels": [{ "name": "Warp", "catno": "WAP9001" }],
            "images": [{ "type": "primary", "uri": format!("{}/cover.png", server.uri()) }],
            "tracklist": [
                { "position": "1", "title": "First Half", "duration": "0:01", "type_": "track" },
                { "position": "2", "title": "Second Half", "duration": "0:01", "type_": "track" }
            ]
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/cover.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(cover_bytes),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn test_download_pipeline_read_only_library_fails_batch_with_policy_violation() {
    let server = MockServer::start().await;
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let mut rx = bus.subscribe();

    let cover_bytes = std::fs::read(fixtures_dir().join("cover.png")).unwrap();
    mount_split_album_mocks(&server, cover_bytes).await;

    let staging_root = TempDir::new().unwrap();
    let library_dir = TempDir::new().unwrap();
    // The destination root is writable on purpose: the gate that must block
    // the import is the global write mode, left at its default (read_only).
    let now = Utc::now();
    db.upsert_library_root(&LibraryRoot {
        root_path: normalize_library_root(library_dir.path()),
        label: None,
        scan_enabled: true,
        write_enabled: true,
        last_scanned_at: None,
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();

    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let discogs: Arc<dyn DiscogsClient> = Arc::new(
        DiscogsHttpClient::new(
            DiscogsConfig {
                base_url: server.uri(),
                token: None,
                user_agent: "SoulCrateE2E/0.1".to_string(),
                requests_per_minute: 60,
            },
            db.clone(),
        )
        .unwrap(),
    );
    let tagger = Arc::new(AutoTagger::new(
        discogs,
        Arc::new(DefaultReleaseMatcher),
        metadata,
        db.clone(),
        bus.clone(),
    ));
    let service = Arc::new(DownloadPipelineService::new(
        db.clone(),
        bus.clone(),
        tagger,
        staging_root.path().to_path_buf(),
    ));

    // Staged FLAC+CUE batch, identical to the happy-path fixture.
    let batch_dir = staging_root.path().join("peer").join("Album");
    std::fs::create_dir_all(&batch_dir).unwrap();
    let image_flac = batch_dir.join("image.flac");
    let cue_path = batch_dir.join("image.cue");
    generate_sine_flac(&image_flac, 440, 2).await;
    std::fs::write(
        &cue_path,
        r#"
PERFORMER "Test Artist"
TITLE "Split Album"
FILE "image.flac" WAVE
  TRACK 01 AUDIO
    TITLE "First Half"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Second Half"
    INDEX 01 00:01:00
"#,
    )
    .unwrap();
    let record = staged_download_record("batch-readonly", &image_flac);
    let download_id = record.id;
    db.upsert_download(&record).await.unwrap();

    assert_eq!(service.scan_pending_batches().await.unwrap(), 1);

    // The batch ends failed with the read-only PolicyViolation message.
    let failed = wait_download_status(&db, download_id, DownloadStatus::Failed).await;
    let message = failed.error_message.unwrap();
    assert!(
        message.contains("policy violation") && message.contains("solo lectura"),
        "unexpected failure message: {message}"
    );

    // The import wrote nothing: library empty, no albums, no FTS hits.
    assert!(
        !has_files(library_dir.path()),
        "read-only library must not receive files"
    );
    assert_eq!(db.list_albums(None, None, 10, 0).await.unwrap(), []);
    assert_eq!(db.search_fts("Split Album", 10, 0).await.unwrap(), []);

    // The batch runner also surfaces the error on the event bus.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut saw_system_error = false;
    while tokio::time::Instant::now() < deadline && !saw_system_error {
        match rx.try_recv() {
            Ok(AppEvent::SystemError {
                component,
                message: bus_message,
            }) if component == "soulseek-pipeline" => {
                saw_system_error = bus_message.contains("solo lectura");
            }
            Ok(_) => {}
            Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
    assert!(
        saw_system_error,
        "expected SystemError carrying the policy violation"
    );
}
