#![allow(clippy::unwrap_used, clippy::expect_used)]

use pretty_assertions::assert_eq;
use soulcrate_core::{
    ActionRunRequest, AlbumImportSpec, AppEvent, AudioFormat, BatchTagPatch, CaseMode,
    ConvertApplyReport, ConvertMode, ConvertRequest, CoreError, DEFAULT_PATH_TEMPLATE,
    DuplicatePolicy, EditableTags, EventBus, FileOrganizer, ImportOutcome, LibraryRepository,
    LibraryWriteMode, MetadataStore, PathTemplateContext, ReorganizeRequest, ReplayGainInfo, Tag,
    TagAction, TagFieldSummary, TagKind,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{
    LIBRARY_WRITE_MODE_KEY, LibraryOrganizer, LibraryReorganizer, LibraryScanner,
    LoftyMetadataStore, MutationManager, TagEditorService, compute_xxh3_file, copy_verify_and_swap,
    render_track_path,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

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

async fn unlocked_mutations(
    db: Arc<SqliteDb>,
    metadata: Arc<dyn MetadataStore>,
) -> Arc<MutationManager> {
    let backup_dir =
        std::env::temp_dir().join(format!("soulcrate-test-backups-{}", uuid::Uuid::new_v4()));
    let manager = Arc::new(MutationManager::new(metadata, db, backup_dir));
    manager
        .set_write_mode(LibraryWriteMode::ApprovalRequired)
        .await
        .unwrap();
    manager
}

async fn register_root(db: &SqliteDb, root: &Path, write_enabled: bool) {
    let root_path = soulcrate_core::normalize_library_root(root);
    db.touch_library_root(&root_path, chrono::Utc::now())
        .await
        .unwrap();
    db.set_library_root_write_enabled(&root_path, write_enabled)
        .await
        .unwrap();
}

#[test]
fn test_lofty_read_write_and_embed_cover_flac_mp3_m4a() {
    let dir = TempDir::new().unwrap();
    let store = LoftyMetadataStore;
    let cover_bytes = std::fs::read(fixtures_dir().join("cover.png")).unwrap();

    for fixture in ["sample.flac", "sample.mp3", "sample.m4a"] {
        let file = copy_fixture(fixture, dir.path());
        let initial = store.read_track_metadata(&file).unwrap();
        // sample.mp3 lleva tags propios («Track Two», pista 2) para que una
        // raíz de prueba con varios fixtures no produzca filas idénticas.
        let expected_title = if fixture == "sample.mp3" {
            "Track Two"
        } else {
            "Track One"
        };
        assert_eq!(initial.title.as_deref(), Some(expected_title));
        assert_eq!(initial.artist.as_deref(), Some("Test Artist"));
        assert!(initial.duration_ms >= 900);
        assert_eq!(initial.sample_rate_hz, 44100);

        let edit = EditableTags {
            title: Some("Updated Title".to_string()),
            artist: Some("Updated Artist".to_string()),
            album_artist: Some("Updated Album Artist".to_string()),
            album: Some("Updated Album".to_string()),
            year: Some(2025),
            track_number: Some(3),
            total_tracks: Some(12),
            disc_number: Some(2),
            total_discs: Some(2),
            genre: Some("Electronic".to_string()),
            style: Some("IDM".to_string()),
            label: Some("Warp Records".to_string()),
            catalog_number: Some("WARP001".to_string()),
            country: Some("UK".to_string()),
            discogs_release_id: Some(1_373_676),
            discogs_format: Some("Vinyl, LP".to_string()),
            replay_gain: Some(ReplayGainInfo {
                track_gain_db: Some(-7.25),
                track_peak: Some(0.95),
                album_gain_db: Some(-7.10),
                album_peak: Some(0.98),
            }),
        };

        store.write_track_metadata(&file, &edit).unwrap();
        store
            .embed_cover_art(&file, &cover_bytes, "image/png")
            .unwrap();

        let after = store.read_track_metadata(&file).unwrap();
        assert_eq!(
            after.title.as_deref(),
            Some("Updated Title"),
            "failed for {fixture}"
        );
        assert_eq!(
            after.artist.as_deref(),
            Some("Updated Artist"),
            "failed for {fixture}"
        );
        assert_eq!(
            after.album.as_deref(),
            Some("Updated Album"),
            "failed for {fixture}"
        );
        assert_eq!(after.track_number, Some(3), "failed for {fixture}");
        assert_eq!(after.disc_number, Some(2), "failed for {fixture}");
        assert_eq!(
            after.label.as_deref(),
            Some("Warp Records"),
            "failed for {fixture}"
        );
        assert_eq!(
            after.catalog_number.as_deref(),
            Some("WARP001"),
            "failed for {fixture}"
        );
        if fixture != "sample.m4a" {
            assert_eq!(after.style.as_deref(), Some("IDM"), "failed for {fixture}");
            assert_eq!(after.country.as_deref(), Some("UK"), "failed for {fixture}");
            assert_eq!(
                after.discogs_release_id,
                Some(1_373_676),
                "failed for {fixture}"
            );
            assert_eq!(
                after.discogs_format.as_deref(),
                Some("Vinyl, LP"),
                "failed for {fixture}"
            );
        }
        assert!(after.has_cover_art, "cover art missing for {fixture}");
        assert!(
            after.replay_gain.track_gain_db.is_some(),
            "replaygain missing for {fixture}"
        );
    }
}

#[test]
fn test_path_template_rendering_and_sanitization() {
    let ctx = PathTemplateContext {
        library_root: PathBuf::from("/mnt/nas/Music"),
        genre: "Hard Rock".to_string(),
        album_artist: "AC/DC".to_string(),
        artist: "AC/DC".to_string(),
        year: Some(1980),
        album: "Back in Black: Remaster?".to_string(),
        format: "FLAC".to_string(),
        disc: 1,
        track: 7,
        title: "You Shook Me All Night Long *".to_string(),
        ext: "flac".to_string(),
    };

    let template = "{LibraryRoot}/{AlbumArtist}/[{Year}] {Album} [{Format}]/{Disc}-{Track:02d} - {Title}.{ext}";
    let rendered = render_track_path(template, &ctx).unwrap();

    assert_eq!(
        rendered,
        PathBuf::from(
            "/mnt/nas/Music/AC_DC/[1980] Back in Black_ Remaster_ [FLAC]/1-07 - You Shook Me All Night Long _.flac"
        )
    );

    // Missing year falls back cleanly
    let ctx_no_year = PathTemplateContext { year: None, ..ctx };
    let rendered_no_year = render_track_path(template, &ctx_no_year).unwrap();
    assert!(rendered_no_year.to_string_lossy().contains("[0000]"));

    // Default NAS-style path template with {Genre}
    let nas_ctx = PathTemplateContext {
        library_root: PathBuf::from("/mnt/nas/musica"),
        genre: "Post-Punk".to_string(),
        album_artist: "A Projection".to_string(),
        artist: "A Projection".to_string(),
        year: Some(2015),
        album: "Exit".to_string(),
        format: "FLAC".to_string(),
        disc: 1,
        track: 1,
        title: "Exit".to_string(),
        ext: "flac".to_string(),
    };
    let nas_rendered = render_track_path(DEFAULT_PATH_TEMPLATE, &nas_ctx).unwrap();
    assert_eq!(
        nas_rendered,
        PathBuf::from("/mnt/nas/musica/Post-Punk/A Projection/2015. Exit/01 - Exit.flac")
    );
}

#[tokio::test]
async fn test_atomic_move_and_cross_device_fallback_with_xxh3() {
    let src_dir = TempDir::new().unwrap();
    let dst_dir = TempDir::new().unwrap();

    let src_file = copy_fixture("sample.flac", src_dir.path());
    let expected_hash = compute_xxh3_file(&src_file).await.unwrap();
    let dst_file = dst_dir.path().join("nested").join("01 - Track.flac");

    // Explicit copy_verify_and_swap (simulating EXDEV cross-device fallback)
    let receipt = copy_verify_and_swap(&src_file, &dst_file).await.unwrap();
    assert_eq!(receipt.xxh3_hash, expected_hash);
    assert!(receipt.used_copy_fallback);
    assert!(dst_file.exists());
    assert!(!src_file.exists());
    assert!(
        !dst_dir
            .path()
            .join("nested")
            .join("01 - Track.flac.soulcrate.tmp")
            .exists()
    );
}

#[tokio::test]
async fn test_duplicate_policy_replace_lossy_with_lossless() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let mut rx = bus.subscribe();

    let organizer = LibraryOrganizer::new(db.clone(), metadata.clone(), bus.clone());

    let lib_root = TempDir::new().unwrap();
    let stage_mp3 = TempDir::new().unwrap();
    let stage_flac = TempDir::new().unwrap();

    // Sacred-library gates (LOTE N6): importing requires the global write mode
    // unlocked and the destination root enabled for writing.
    register_root(&db, lib_root.path(), true).await;
    db.set_app_setting(
        LIBRARY_WRITE_MODE_KEY,
        LibraryWriteMode::ApprovalRequired.as_str(),
    )
    .await
    .unwrap();

    copy_fixture("sample.mp3", stage_mp3.path());
    copy_fixture("sample.flac", stage_flac.path());

    let spec_mp3 = AlbumImportSpec {
        library_root: lib_root.path().to_path_buf(),
        path_template: "{LibraryRoot}/{AlbumArtist}/[{Year}] {Album} [{Format}]/{Disc}-{Track:02d} - {Title}.{ext}".to_string(),
        album_artist: "Test Artist".to_string(),
        album_title: "Test Album".to_string(),
        genre: Some("Electronic".to_string()),
        year: Some(2024),
        release_date: Some("2024-01-01".to_string()),
        discogs_release_id: Some(1001),
        discogs_master_id: Some(2002),
        label: Some("Test Label".to_string()),
        catalog_number: Some("TL-01".to_string()),
        match_score: Some(0.99),
        tags: vec![Tag {
            name: "Electronic".to_string(),
            kind: TagKind::Genre,
        }],
    };

    let res1 = organizer
        .import_album(
            stage_mp3.path(),
            &spec_mp3,
            DuplicatePolicy::ReplaceLossyWithLossless,
        )
        .await
        .unwrap();
    let old_album_id = match res1 {
        ImportOutcome::Imported {
            album_id,
            track_count,
        } => {
            assert_eq!(track_count, 1);
            album_id
        }
        other => panic!("expected Imported, got {other:?}"),
    };

    let old_album = db.get_album(old_album_id).await.unwrap().unwrap();
    assert!(!old_album.album.is_lossless);
    let old_track_path = PathBuf::from(&old_album.tracks[0].file_path);
    assert!(old_track_path.exists());

    // Now import lossless FLAC version of the same album
    let res2 = organizer
        .import_album(
            stage_flac.path(),
            &spec_mp3,
            DuplicatePolicy::ReplaceLossyWithLossless,
        )
        .await
        .unwrap();
    let new_album_id = match res2 {
        ImportOutcome::ReplacedLossy {
            old_album_id: old_id,
            new_album_id,
            track_count,
        } => {
            assert_eq!(old_id, old_album_id);
            assert_eq!(track_count, 1);
            new_album_id
        }
        other => panic!("expected ReplacedLossy, got {other:?}"),
    };

    assert!(db.get_album(old_album_id).await.unwrap().is_none());
    assert!(!old_track_path.exists(), "old lossy file should be removed");
    let new_album = db.get_album(new_album_id).await.unwrap().unwrap();
    assert!(new_album.album.is_lossless);
    assert_eq!(new_album.album.format, AudioFormat::Flac.as_str());

    let mut saw_replaced = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, AppEvent::AlbumReplaced { .. }) {
            saw_replaced = true;
        }
    }
    assert!(saw_replaced, "expected AppEvent::AlbumReplaced");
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

#[tokio::test]
async fn test_import_album_respects_library_write_gates() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let organizer = LibraryOrganizer::new(db.clone(), metadata, bus);

    let lib_root = TempDir::new().unwrap();
    let staging = TempDir::new().unwrap();
    let staged_file = copy_fixture("sample.flac", staging.path());
    let staged_bytes = std::fs::read(&staged_file).unwrap();

    let spec = AlbumImportSpec {
        library_root: lib_root.path().to_path_buf(),
        path_template: "{LibraryRoot}/{AlbumArtist}/{Album}/{Track:02d} - {Title}.{ext}"
            .to_string(),
        album_artist: "Test Artist".to_string(),
        album_title: "Gated Album".to_string(),
        genre: Some("Electronic".to_string()),
        year: Some(2024),
        release_date: None,
        discogs_release_id: Some(3001),
        discogs_master_id: Some(4001),
        label: None,
        catalog_number: None,
        match_score: Some(0.95),
        tags: vec![],
    };

    // 1. Global read-only mode (the default) blocks the import even with a
    //    writable root registered: nothing moves and nothing is indexed.
    register_root(&db, lib_root.path(), true).await;
    let err = organizer
        .import_album(staging.path(), &spec, DuplicatePolicy::KeepBoth)
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::PolicyViolation(_)));
    assert!(err.to_string().contains("solo lectura"), "{err}");
    assert_eq!(
        std::fs::read(&staged_file).unwrap(),
        staged_bytes,
        "staged file must not be touched"
    );
    assert!(!has_files(lib_root.path()), "library must stay empty");
    assert_eq!(db.list_albums(None, None, 10, 0).await.unwrap(), []);

    // 2. Write mode unlocked but the destination root has write_enabled=false.
    db.set_app_setting(
        LIBRARY_WRITE_MODE_KEY,
        LibraryWriteMode::ApprovalRequired.as_str(),
    )
    .await
    .unwrap();
    register_root(&db, lib_root.path(), false).await;
    let err = organizer
        .import_album(staging.path(), &spec, DuplicatePolicy::KeepBoth)
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::PolicyViolation(_)));
    assert!(err.to_string().contains("raíz habilitada"), "{err}");
    assert_eq!(
        std::fs::read(&staged_file).unwrap(),
        staged_bytes,
        "staged file must not be touched"
    );
    assert!(!has_files(lib_root.path()), "library must stay empty");
    assert_eq!(db.list_albums(None, None, 10, 0).await.unwrap(), []);

    // 3. Both gates open: the very same import succeeds and moves the file.
    register_root(&db, lib_root.path(), true).await;
    let outcome = organizer
        .import_album(staging.path(), &spec, DuplicatePolicy::KeepBoth)
        .await
        .unwrap();
    match outcome {
        ImportOutcome::Imported { track_count, .. } => assert_eq!(track_count, 1),
        other => panic!("expected Imported, got {other:?}"),
    }
    assert!(
        !staged_file.exists(),
        "staged file must move into the library"
    );
    assert!(
        has_files(lib_root.path()),
        "library must contain the import"
    );
    assert_eq!(db.list_albums(None, None, 10, 0).await.unwrap().len(), 1);
}

#[tokio::test]
async fn test_scanner_indexes_library_and_emits_events() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let mut rx = bus.subscribe();

    let lib_dir = TempDir::new().unwrap();
    let album_dir = lib_dir.path().join("Test Artist").join("Test Album");
    std::fs::create_dir_all(&album_dir).unwrap();
    copy_fixture("sample.flac", &album_dir);

    let scanner = LibraryScanner::new(db.clone(), metadata, bus);
    let indexed = scanner.scan_directory(lib_dir.path()).await.unwrap();
    assert_eq!(indexed, 1);

    let hits = db.search_fts("Test Album", 10, 0).await.unwrap();
    assert_eq!(hits.len(), 1);

    let mut saw_added = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, AppEvent::AlbumAdded { .. }) {
            saw_added = true;
        }
    }
    assert!(saw_added, "expected AppEvent::AlbumAdded");
}

#[tokio::test]
async fn test_scanner_skips_nas_aux_dirs_and_indexes_discogs_tags_and_cover() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);

    let lib_dir = TempDir::new().unwrap();
    // Auxiliary dirs that must be skipped
    for ignored in [".albumart", ".covers", "playlists"] {
        let dir = lib_dir.path().join(ignored);
        std::fs::create_dir_all(&dir).unwrap();
        copy_fixture("sample.mp3", &dir);
    }

    // Real NAS-style album dir with Cover.jpg and Discogs tags
    let album_dir = lib_dir
        .path()
        .join("Darkwave")
        .join("Astaron")
        .join("1987. Astaron");
    std::fs::create_dir_all(&album_dir).unwrap();
    let track_path = copy_fixture("sample.flac", &album_dir);
    std::fs::write(album_dir.join("Cover.jpg"), b"fake-jpeg").unwrap();

    let edit = EditableTags {
        title: Some("Black Galley".to_string()),
        artist: Some("Astaron".to_string()),
        album_artist: Some("Astaron".to_string()),
        album: Some("Astaron".to_string()),
        year: Some(1987),
        track_number: Some(1),
        total_tracks: Some(1),
        disc_number: Some(1),
        total_discs: Some(1),
        genre: Some("Darkwave".to_string()),
        style: Some("Coldwave".to_string()),
        label: Some("Ton Um Ton Records".to_string()),
        catalog_number: Some("TUT 1187".to_string()),
        country: Some("Austria".to_string()),
        discogs_release_id: Some(1_373_676),
        discogs_format: Some("Vinyl, LP".to_string()),
        replay_gain: None,
    };
    metadata.write_track_metadata(&track_path, &edit).unwrap();

    let scanner = LibraryScanner::new(db.clone(), metadata, bus);
    let indexed = scanner.scan_directory(lib_dir.path()).await.unwrap();
    assert_eq!(indexed, 1, "auxiliary directories must be ignored");

    // FTS5 search by style tag
    let hits = db.search_fts("Coldwave", 10, 0).await.unwrap();
    assert_eq!(hits.len(), 1);
    let loaded = db.get_album(hits[0].album_id).await.unwrap().unwrap();
    assert_eq!(loaded.album.discogs_release_id, Some(1_373_676));
    assert_eq!(loaded.album.label.as_deref(), Some("Ton Um Ton Records"));
    assert_eq!(loaded.album.catalog_number.as_deref(), Some("TUT 1187"));
    assert_eq!(
        loaded.album.cover_path.as_deref(),
        Some(album_dir.join("Cover.jpg").to_string_lossy().as_ref())
    );
}

#[tokio::test]
async fn test_extended_tags_and_batch_patch_with_selective_reindex() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let scanner = LibraryScanner::new(db.clone(), metadata.clone(), bus);
    let manager = unlocked_mutations(db.clone(), metadata.clone()).await;
    let editor = TagEditorService::new(metadata.clone(), manager);

    let indexed_dir = TempDir::new().unwrap();
    let unindexed_dir = TempDir::new().unwrap();

    let f1 = copy_fixture("sample.flac", indexed_dir.path());
    let f2_src = fixtures_dir().join("sample.mp3");
    let f2 = indexed_dir.path().join("02 - second.mp3");
    std::fs::copy(&f2_src, &f2).unwrap();

    // Give f1 and f2 different titles so summary reports Varies for TITLE, Same for ALBUM
    metadata
        .write_track_metadata(
            &f1,
            &EditableTags {
                title: Some("Alpha".to_string()),
                album: Some("Shared Album".to_string()),
                style: Some("OldStyle".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    metadata
        .write_track_metadata(
            &f2,
            &EditableTags {
                title: Some("Beta".to_string()),
                album: Some("Shared Album".to_string()),
                style: Some("OldStyle".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

    // Index only indexed_dir
    scanner.scan_directory(indexed_dir.path()).await.unwrap();
    register_root(&db, indexed_dir.path(), true).await;
    register_root(&db, unindexed_dir.path(), true).await;

    let unindexed_file = copy_fixture("sample.flac", unindexed_dir.path());

    // 1. Inspect indexed_dir: TITLE varies, ALBUM is Same("Shared Album")
    let inspection = editor
        .list_directory_tags(indexed_dir.path(), false)
        .unwrap();
    assert_eq!(inspection.files.len(), 2);
    assert_eq!(
        inspection.common_fields.get("TITLE"),
        Some(&TagFieldSummary::Varies)
    );
    assert_eq!(
        inspection.common_fields.get("ALBUM"),
        Some(&TagFieldSummary::Same {
            value: "Shared Album".to_string()
        })
    );

    // 2. Patch indexed_dir + unindexed_dir: set Style=Coldwave, CUSTOM_TAG=Z, remove nothing first
    let mut set_fields = std::collections::BTreeMap::new();
    set_fields.insert("Style".to_string(), "Coldwave".to_string());
    set_fields.insert("CUSTOM_TAG".to_string(), "Z".to_string());

    let patch = BatchTagPatch {
        file_paths: vec![f1.clone(), f2.clone(), unindexed_file.clone()],
        set_fields,
        remove_fields: vec![],
    };
    let preview = editor.preview_patch(&patch).await.unwrap();
    let report = editor
        .apply_patch(preview.plan_id, Some(&scanner))
        .await
        .unwrap();
    assert_eq!(report.updated_files, 3);
    assert_eq!(
        report.reindexed_dirs, 1,
        "only indexed_dir should be reindexed"
    );
    assert_eq!(report.errors, Vec::<String>::new());

    // Verify FTS5 sees the updated Style tag
    let hits = db.search_fts("Coldwave", 10, 0).await.unwrap();
    assert_eq!(hits.len(), 2);

    // 3. Remove CUSTOM_TAG from f1
    let remove_patch = BatchTagPatch {
        file_paths: vec![f1.clone()],
        set_fields: std::collections::BTreeMap::new(),
        remove_fields: vec!["CUSTOM_TAG".to_string()],
    };
    let remove_preview = editor.preview_patch(&remove_patch).await.unwrap();
    editor
        .apply_patch(remove_preview.plan_id, Some(&scanner))
        .await
        .unwrap();
    let ext = metadata.read_extended_tags(&f1).unwrap();
    assert!(!ext.contains_key("CUSTOM_TAG"));
}

#[tokio::test]
async fn test_converters_preview_and_apply_all_three_modes() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let manager = unlocked_mutations(db.clone(), metadata.clone()).await;
    let editor = TagEditorService::new(metadata.clone(), manager);

    let root = TempDir::new().unwrap();
    register_root(&db, root.path(), true).await;
    let album_dir = root
        .path()
        .join("Post-Punk")
        .join("A Projection")
        .join("2015. Exit");
    std::fs::create_dir_all(&album_dir).unwrap();

    let src = fixtures_dir().join("sample.flac");
    let f1 = album_dir.join("01 - exit.flac");
    let f2 = album_dir.join("02 - camera.flac");
    std::fs::copy(&src, &f1).unwrap();
    std::fs::copy(&src, &f2).unwrap();

    // 1. Filename -> Tag (4-segment NAS path)
    let ftt_req = ConvertRequest {
        mode: ConvertMode::FilenameToTag,
        file_paths: vec![f1.clone(), f2.clone()],
        pattern: "%genre%/%albumartist%/%year%. %album%/%track% - %title%".to_string(),
        target_field: None,
        base_dir: None,
    };
    let ftt_preview = editor.preview_convert(&ftt_req).await.unwrap();
    let ftt_report: ConvertApplyReport = editor
        .apply_convert(ftt_preview.plan_id, None)
        .await
        .unwrap();
    assert_eq!(ftt_report.applied_files, 2);

    let m1 = metadata.read_track_metadata(&f1).unwrap();
    assert_eq!(m1.genre.as_deref(), Some("Post-Punk"));
    assert_eq!(m1.album_artist.as_deref(), Some("A Projection"));
    assert_eq!(m1.year, Some(2015));
    assert_eq!(m1.album.as_deref(), Some("Exit"));
    assert_eq!(m1.track_number, Some(1));
    assert_eq!(m1.title.as_deref(), Some("exit"));

    // 2. Tag -> Tag ($caps2)
    let ttt_req = ConvertRequest {
        mode: ConvertMode::TagToTag,
        file_paths: vec![f1.clone(), f2.clone()],
        pattern: "$caps2(%title%)".to_string(),
        target_field: Some("TITLE".to_string()),
        base_dir: None,
    };
    let ttt_preview = editor.preview_convert(&ttt_req).await.unwrap();
    editor
        .apply_convert(ttt_preview.plan_id, None)
        .await
        .unwrap();
    assert_eq!(
        metadata.read_track_metadata(&f1).unwrap().title.as_deref(),
        Some("Exit")
    );

    // 3. Tag -> Filename (collision detection + atomic rename)
    let collision_req = ConvertRequest {
        mode: ConvertMode::TagToFilename,
        file_paths: vec![f1.clone(), f2.clone()],
        pattern: "%album%".to_string(),
        target_field: None,
        base_dir: None,
    };
    let collision_preview = editor.preview_convert(&collision_req).await.unwrap();
    assert!(collision_preview.items.iter().all(|i| i.warning.is_some()));

    let rename_req = ConvertRequest {
        mode: ConvertMode::TagToFilename,
        file_paths: vec![f1.clone(), f2.clone()],
        pattern: "$num(%track%,2) - %title%".to_string(),
        target_field: None,
        base_dir: None,
    };
    let rename_preview = editor.preview_convert(&rename_req).await.unwrap();
    let rename_report = editor
        .apply_convert(rename_preview.plan_id, None)
        .await
        .unwrap();
    assert_eq!(rename_report.applied_files, 2);
    assert!(album_dir.join("01 - Exit.flac").exists());
    assert!(album_dir.join("02 - Camera.flac").exists());
}

#[tokio::test]
async fn test_actions_autonumber_cover_and_undo() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let manager = unlocked_mutations(db.clone(), metadata.clone()).await;
    let editor = TagEditorService::new(metadata.clone(), manager);

    let root = TempDir::new().unwrap();
    register_root(&db, root.path(), true).await;
    let f1 = root.path().join("a.flac");
    let f2 = root.path().join("b.flac");
    std::fs::copy(fixtures_dir().join("sample.flac"), &f1).unwrap();
    std::fs::copy(fixtures_dir().join("sample.flac"), &f2).unwrap();

    metadata
        .write_track_metadata(
            &f1,
            &EditableTags {
                title: Some("first_song (2)".to_string()),
                artist: Some("Bauhaus (3)".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

    // 1. Apply Action group: Replace '_' -> ' ', RegexReplace ' (n)' at end, CaseConversion Title, AutoNumber
    let req = ActionRunRequest {
        file_paths: vec![f1.clone(), f2.clone()],
        actions: vec![
            TagAction::Replace {
                field: "_ALL".to_string(),
                from: "_".to_string(),
                to: " ".to_string(),
                case_sensitive: true,
            },
            TagAction::RegexReplace {
                field: "_ALL".to_string(),
                pattern: r"\s*\(\d+\)$".to_string(),
                replacement: String::new(),
            },
            TagAction::CaseConversion {
                field: "TITLE".to_string(),
                mode: CaseMode::Title,
            },
            TagAction::AutoNumber {
                start_track: 1,
                pad_width: 2,
                save_total_tracks: true,
                reset_per_dir: true,
                disc_number: Some(1),
                total_discs: Some(2),
            },
        ],
    };

    let preview = editor.preview_actions(&req).await.unwrap();
    let report = editor.apply_actions(preview.plan_id, None).await.unwrap();
    assert_eq!(report.applied_files, 2);
    assert!(report.undo_batch_id.is_some());

    let m1 = metadata.read_track_metadata(&f1).unwrap();
    assert_eq!(m1.title.as_deref(), Some("First Song"));
    assert_eq!(m1.artist.as_deref(), Some("Bauhaus"));
    assert_eq!(m1.track_number, Some(1));
    assert_eq!(m1.total_tracks, Some(2));
    assert_eq!(m1.disc_number, Some(1));
    assert_eq!(m1.total_discs, Some(2));

    let m2 = metadata.read_track_metadata(&f2).unwrap();
    assert_eq!(m2.track_number, Some(2));

    // 2. Undo restores f1's original title and artist
    let undo = editor.undo_last(None).await.unwrap();
    assert_eq!(undo.restored_files, 2);
    let m1_restored = metadata.read_track_metadata(&f1).unwrap();
    assert_eq!(m1_restored.title.as_deref(), Some("first_song (2)"));
    assert_eq!(m1_restored.artist.as_deref(), Some("Bauhaus (3)"));

    // 3. Cover Art import -> inspect -> export -> remove
    let cover_src = fixtures_dir().join("cover.png");
    let imp_plan = editor
        .plan_cover_import(&[f1.clone(), f2.clone()], &cover_src)
        .await
        .unwrap();
    let imp = editor
        .apply_cover_plan(imp_plan.plan_id, None)
        .await
        .unwrap();
    assert_eq!(imp.updated_files, 2);

    let inspected = editor.inspect_cover(&f1).unwrap().unwrap();
    assert_eq!(inspected.mime_type, "image/png");
    assert_ne!(inspected.data_base64, "");

    let exp_plan = editor
        .plan_cover_export(&[f1.clone(), f2.clone()], "Cover.png")
        .await
        .unwrap();
    let exp = editor
        .apply_cover_plan(exp_plan.plan_id, None)
        .await
        .unwrap();
    assert_eq!(exp.exported_paths.len(), 1);
    assert!(root.path().join("Cover.png").exists());

    let rem_plan = editor
        .plan_cover_remove(std::slice::from_ref(&f1))
        .await
        .unwrap();
    let rem = editor
        .apply_cover_plan(rem_plan.plan_id, None)
        .await
        .unwrap();
    assert_eq!(rem.updated_files, 1);
    assert!(editor.inspect_cover(&f1).unwrap().is_none());
}

#[tokio::test]
async fn test_incremental_scan_reuses_unchanged_tracks_and_preserves_stats() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let lib_dir = TempDir::new().unwrap();
    let album_dir = lib_dir.path().join("Test Artist").join("Test Album");
    std::fs::create_dir_all(&album_dir).unwrap();
    copy_fixture("sample.flac", &album_dir);

    let scanner = LibraryScanner::new(db.clone(), metadata, bus);
    let first = scanner
        .scan_directory_with_report(lib_dir.path())
        .await
        .unwrap();
    assert_eq!(first.scanned_files, 1);
    assert_eq!(first.indexed_tracks, 1);
    assert_eq!(first.unchanged_tracks, 0);
    assert_eq!(first.missing_tracks, 0);

    let albums = db.list_albums(None, None, 10, 0).await.unwrap();
    assert_eq!(albums.len(), 1);
    let album_id = albums[0].id;
    let loaded = db.get_album(album_id).await.unwrap().unwrap();
    let track = loaded.tracks[0].clone();
    let original_added_at = track.added_at;

    sqlx::query("UPDATE tracks SET play_count = 5 WHERE id = ?1")
        .bind(track.id.to_string())
        .execute(db.pool())
        .await
        .unwrap();

    let second = scanner
        .scan_directory_with_report(lib_dir.path())
        .await
        .unwrap();
    assert_eq!(second.scanned_files, 1);
    assert_eq!(second.indexed_tracks, 1);
    assert_eq!(
        second.unchanged_tracks, 1,
        "unchanged file must be reused without re-probing"
    );
    assert_eq!(second.missing_tracks, 0);

    let reloaded = db.get_album(album_id).await.unwrap().unwrap();
    assert_eq!(reloaded.tracks.len(), 1);
    assert_eq!(
        reloaded.tracks[0].id, track.id,
        "track identity must be stable"
    );
    assert_eq!(reloaded.tracks[0].play_count, 5);
    assert_eq!(reloaded.tracks[0].added_at, original_added_at);
    assert_eq!(reloaded.album.id, album_id);
    assert_eq!(reloaded.album.added_at, albums[0].added_at);

    let root = soulcrate_core::normalize_library_root(lib_dir.path());
    let runs = db.list_scan_runs(Some(&root), 10).await.unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].status, soulcrate_core::ScanRunStatus::Completed);
    assert_eq!(runs[0].unchanged_tracks, 1);
    let roots = db.list_library_roots().await.unwrap();
    assert!(
        roots
            .iter()
            .any(|r| r.root_path == root && r.last_scanned_at.is_some())
    );
}

#[tokio::test]
async fn test_incremental_scan_marks_missing_and_revives_same_identity() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let lib_dir = TempDir::new().unwrap();
    let album_dir = lib_dir.path().join("Test Artist").join("Test Album");
    std::fs::create_dir_all(&album_dir).unwrap();
    let file_path = copy_fixture("sample.flac", &album_dir);

    let scanner = LibraryScanner::new(db.clone(), metadata, bus);
    scanner.scan_directory(lib_dir.path()).await.unwrap();
    let album = db.list_albums(None, None, 10, 0).await.unwrap().remove(0);
    let original_track_id = db.get_album(album.id).await.unwrap().unwrap().tracks[0].id;

    std::fs::remove_file(&file_path).unwrap();
    let after_delete = scanner
        .scan_directory_with_report(lib_dir.path())
        .await
        .unwrap();
    assert_eq!(after_delete.indexed_tracks, 0);
    assert_eq!(after_delete.missing_tracks, 1);

    let loaded = db.get_album(album.id).await.unwrap().unwrap();
    assert!(loaded.tracks[0].missing_at.is_some());
    assert_eq!(db.search_fts("Test Album", 10, 0).await.unwrap().len(), 0);
    assert_eq!(db.list_albums(None, None, 10, 0).await.unwrap().len(), 0);

    copy_fixture("sample.flac", &album_dir);
    let after_restore = scanner
        .scan_directory_with_report(lib_dir.path())
        .await
        .unwrap();
    assert_eq!(after_restore.indexed_tracks, 1);
    assert_eq!(after_restore.missing_tracks, 0);
    let revived = db.get_album(album.id).await.unwrap().unwrap();
    assert_eq!(revived.tracks[0].id, original_track_id);
    assert!(revived.tracks[0].missing_at.is_none());
    assert_eq!(db.search_fts("Test Album", 10, 0).await.unwrap().len(), 1);
}

#[tokio::test]
async fn test_incremental_scan_detects_rename_and_preserves_stats() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let lib_dir = TempDir::new().unwrap();
    let album_dir = lib_dir.path().join("Test Artist").join("Test Album");
    std::fs::create_dir_all(&album_dir).unwrap();
    let file_path = copy_fixture("sample.flac", &album_dir);

    let scanner = LibraryScanner::new(db.clone(), metadata, bus);
    scanner.scan_directory(lib_dir.path()).await.unwrap();
    let album = db.list_albums(None, None, 10, 0).await.unwrap().remove(0);
    let original = db.get_album(album.id).await.unwrap().unwrap().tracks[0].clone();
    sqlx::query("UPDATE tracks SET play_count = 3 WHERE id = ?1")
        .bind(original.id.to_string())
        .execute(db.pool())
        .await
        .unwrap();

    let renamed = album_dir.join("sample-renamed.flac");
    std::fs::rename(&file_path, &renamed).unwrap();

    let report = scanner
        .scan_directory_with_report(lib_dir.path())
        .await
        .unwrap();
    assert_eq!(report.indexed_tracks, 1);
    assert_eq!(report.missing_tracks, 0);

    let loaded = db.get_album(album.id).await.unwrap().unwrap();
    assert_eq!(loaded.tracks.len(), 1);
    assert_eq!(
        loaded.tracks[0].id, original.id,
        "rename must keep identity"
    );
    assert_eq!(loaded.tracks[0].file_path, renamed.to_string_lossy());
    assert_eq!(loaded.tracks[0].play_count, 3);
    assert_eq!(db.search_fts("Test Album", 10, 0).await.unwrap().len(), 1);
}

#[tokio::test]
async fn test_incremental_scan_reattaches_file_moved_to_another_album() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let lib_dir = TempDir::new().unwrap();
    let album_dir = lib_dir.path().join("Test Artist").join("Test Album");
    std::fs::create_dir_all(&album_dir).unwrap();
    let file_path = copy_fixture("sample.flac", &album_dir);

    let scanner = LibraryScanner::new(db.clone(), metadata, bus);
    scanner.scan_directory(lib_dir.path()).await.unwrap();
    let old_album = db.list_albums(None, None, 10, 0).await.unwrap().remove(0);
    let original = db.get_album(old_album.id).await.unwrap().unwrap().tracks[0].clone();

    let new_album_dir = lib_dir.path().join("Other Artist").join("Other Album");
    std::fs::create_dir_all(&new_album_dir).unwrap();
    let moved_path = new_album_dir.join("sample.flac");
    std::fs::rename(&file_path, &moved_path).unwrap();

    let report = scanner
        .scan_directory_with_report(lib_dir.path())
        .await
        .unwrap();
    assert_eq!(report.indexed_tracks, 1);
    assert_eq!(report.missing_tracks, 0);

    let albums = db.list_albums(None, None, 10, 0).await.unwrap();
    assert_eq!(albums.len(), 1, "old empty album must be cleaned up");
    let new_album_id = albums[0].id;
    assert_ne!(new_album_id, old_album.id);
    assert!(db.get_album(old_album.id).await.unwrap().is_none());
    let loaded = db.get_album(new_album_id).await.unwrap().unwrap();
    assert_eq!(loaded.tracks.len(), 1);
    assert_eq!(loaded.tracks[0].id, original.id, "move must keep identity");
    assert_eq!(loaded.tracks[0].file_path, moved_path.to_string_lossy());
}

#[tokio::test]
async fn test_reorganizer_preview_apply_and_undo_with_cover() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(32);
    let lib_dir = TempDir::new().unwrap();
    let album_dir = lib_dir.path().join("misc").join("album1");
    std::fs::create_dir_all(&album_dir).unwrap();
    let track_path = copy_fixture("sample.flac", &album_dir);
    std::fs::copy(
        fixtures_dir().join("cover.png"),
        album_dir.join("cover.png"),
    )
    .unwrap();
    metadata
        .write_track_metadata(
            &track_path,
            &EditableTags {
                title: Some("Exit".to_string()),
                artist: Some("A Projection".to_string()),
                album_artist: Some("A Projection".to_string()),
                album: Some("Exit".to_string()),
                year: Some(2015),
                track_number: Some(1),
                disc_number: Some(1),
                genre: Some("Post-Punk".to_string()),
                style: Some("Coldwave".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

    let scanner = LibraryScanner::new(db.clone(), metadata.clone(), bus);
    scanner.scan_directory(lib_dir.path()).await.unwrap();
    let album = db.list_albums(None, None, 10, 0).await.unwrap().remove(0);
    let before = db.get_album(album.id).await.unwrap().unwrap();
    assert!(before.album.root_path.ends_with("misc/album1"));
    assert!(before.album.cover_path.is_some());

    register_root(&db, lib_dir.path(), true).await;
    let manager = unlocked_mutations(db.clone(), metadata.clone()).await;
    let backup_root = manager.backup_root().to_path_buf();
    let reorganizer = LibraryReorganizer::new(db.clone(), manager);
    let req = ReorganizeRequest {
        root: lib_dir.path().to_path_buf(),
        path_template: DEFAULT_PATH_TEMPLATE.to_string(),
        album_ids: None,
    };

    let preview = reorganizer.preview(&req).await.unwrap();
    assert_eq!(preview.changed_files, 1);
    assert_eq!(preview.conflicts, 0);
    let item = preview.items.iter().find(|i| i.changed).unwrap();
    let expected_new = lib_dir
        .path()
        .join("Post-Punk")
        .join("A Projection")
        .join("2015. Exit")
        .join("01 - Exit.flac");
    assert_eq!(item.new_path, expected_new);

    let report = reorganizer.apply_plan(preview.plan_id).await.unwrap();
    assert_eq!(report.moved_files, 1);
    assert_eq!(report.updated_albums, 1);
    assert_eq!(report.skipped_files, 0);
    assert!(report.errors.is_empty(), "errors: {:?}", report.errors);
    assert!(expected_new.exists());
    assert!(!track_path.exists());
    let new_cover = expected_new.parent().unwrap().join("cover.png");
    assert!(new_cover.exists());
    assert!(!album_dir.join("cover.png").exists());

    let after = db.get_album(album.id).await.unwrap().unwrap();
    assert_eq!(after.tracks[0].file_path, expected_new.to_string_lossy());
    assert_eq!(
        after.album.root_path,
        expected_new.parent().unwrap().to_string_lossy()
    );
    assert_eq!(
        after.album.cover_path.as_deref(),
        Some(new_cover.to_string_lossy().as_ref())
    );
    assert_eq!(after.tracks[0].id, before.tracks[0].id);

    let second_preview = reorganizer.preview(&req).await.unwrap();
    assert_eq!(second_preview.changed_files, 0);

    // Simulated restart: undo must still work from the SQLite journal + backups.
    let restarted_manager = Arc::new(MutationManager::new(metadata, db.clone(), backup_root));
    let reorganizer = LibraryReorganizer::new(db.clone(), restarted_manager);
    let undo = reorganizer.undo_last().await.unwrap();
    assert_eq!(undo.restored_files, 1);
    assert_eq!(undo.updated_albums, 1);
    assert!(undo.errors.is_empty(), "errors: {:?}", undo.errors);
    assert!(track_path.exists());
    assert!(!expected_new.exists());
    assert!(album_dir.join("cover.png").exists());
    let restored = db.get_album(album.id).await.unwrap().unwrap();
    assert_eq!(restored.album.root_path, before.album.root_path);
    assert_eq!(restored.album.cover_path, before.album.cover_path);
    assert_eq!(restored.tracks[0].file_path, before.tracks[0].file_path);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_mutation_safety_read_only_invalidation_backup_and_persistent_undo() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let root = TempDir::new().unwrap();
    let backup_dir = root.path().join("mutation-backups");
    let file = copy_fixture("sample.flac", root.path());
    let original_bytes = std::fs::read(&file).unwrap();
    let original_meta = metadata.read_track_metadata(&file).unwrap();

    let manager = Arc::new(MutationManager::new(
        metadata.clone(),
        db.clone(),
        backup_dir.clone(),
    ));
    let editor = TagEditorService::new(metadata.clone(), manager.clone());
    register_root(&db, root.path(), false).await;

    // 1. Preview is allowed in read-only mode, apply is rejected and file is untouched.
    let mut set_fields = std::collections::BTreeMap::new();
    set_fields.insert("GENRE".to_string(), "Post-Punk".to_string());
    let preview = editor
        .preview_patch(&BatchTagPatch {
            file_paths: vec![file.clone()],
            set_fields: set_fields.clone(),
            remove_fields: vec![],
        })
        .await
        .unwrap();
    assert_eq!(preview.items[0].changes[0].field, "GENRE");
    let err = editor.apply_patch(preview.plan_id, None).await.unwrap_err();
    assert!(matches!(err, CoreError::PolicyViolation(_)));
    assert_eq!(std::fs::read(&file).unwrap(), original_bytes);

    // 2. Unlock globally; the root still lacks write permission, so apply stays blocked.
    manager
        .set_write_mode(LibraryWriteMode::ApprovalRequired)
        .await
        .unwrap();
    let root_blocked = editor.apply_patch(preview.plan_id, None).await.unwrap_err();
    assert!(matches!(root_blocked, CoreError::PolicyViolation(_)));
    assert_eq!(std::fs::read(&file).unwrap(), original_bytes);
    assert_eq!(
        manager.get_plan(preview.plan_id).await.unwrap().0.status,
        "preview"
    );
    register_root(&db, root.path(), true).await;

    let report = editor.apply_patch(preview.plan_id, None).await.unwrap();
    assert_eq!(report.updated_files, 1);
    assert_eq!(
        metadata
            .read_track_metadata(&file)
            .unwrap()
            .genre
            .as_deref(),
        Some("Post-Punk")
    );
    let applied_bytes = std::fs::read(&file).unwrap();
    assert_ne!(applied_bytes, original_bytes);
    let (plan, files) = manager.get_plan(preview.plan_id).await.unwrap();
    assert_eq!(plan.status, "applied");
    assert!(
        files[0]
            .backup_path
            .as_deref()
            .is_some_and(|p| Path::new(p).is_file())
    );

    // 3. Simulated restart: a fresh manager/editor sharing DB+backup dir can undo byte-for-byte.
    let manager2 = Arc::new(MutationManager::new(
        metadata.clone(),
        db.clone(),
        backup_dir,
    ));
    let editor2 = TagEditorService::new(metadata.clone(), manager2.clone());
    let undo = editor2.undo_last(None).await.unwrap();
    assert_eq!(undo.restored_files, 1);
    assert_eq!(std::fs::read(&file).unwrap(), original_bytes);
    assert_eq!(
        manager2.get_plan(preview.plan_id).await.unwrap().0.status,
        "undone"
    );
    assert!(
        !manager2
            .backup_root()
            .join(preview.plan_id.to_string())
            .exists(),
        "undo must remove the plan's backup directory"
    );
    assert_eq!(
        metadata.read_track_metadata(&file).unwrap().genre,
        original_meta.genre
    );

    // 4. External change between preview and apply invalidates the plan.
    let invalid_preview = editor2
        .preview_patch(&BatchTagPatch {
            file_paths: vec![file.clone()],
            set_fields,
            remove_fields: vec![],
        })
        .await
        .unwrap();
    metadata
        .write_track_metadata(
            &file,
            &EditableTags {
                title: Some("External Edit".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    let err = editor2
        .apply_patch(invalid_preview.plan_id, None)
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::PolicyViolation(_)));
    assert_eq!(
        metadata
            .read_track_metadata(&file)
            .unwrap()
            .title
            .as_deref(),
        Some("External Edit")
    );
    assert_eq!(
        manager2
            .get_plan(invalid_preview.plan_id)
            .await
            .unwrap()
            .0
            .status,
        "failed"
    );

    // 5. Cover import and cover removal undo restore exact bytes; read-only blocks undo too.
    let before_cover = std::fs::read(&file).unwrap();
    let cover_plan = editor2
        .plan_cover_import(
            std::slice::from_ref(&file),
            &fixtures_dir().join("cover.png"),
        )
        .await
        .unwrap();
    let cover_report = editor2
        .apply_cover_plan(cover_plan.plan_id, None)
        .await
        .unwrap();
    assert_eq!(cover_report.updated_files, 1);
    assert!(editor2.inspect_cover(&file).unwrap().is_some());

    // 6. Cover export creates a file; undo removes exactly that created file.
    let export_plan = editor2
        .plan_cover_export(std::slice::from_ref(&file), "Cover.png")
        .await
        .unwrap();
    let export = editor2
        .apply_cover_plan(export_plan.plan_id, None)
        .await
        .unwrap();
    assert_eq!(export.exported_paths.len(), 1);
    let exported_file = export.exported_paths[0].clone();
    assert!(exported_file.is_file());
    let export_undo = editor2.undo_last(None).await.unwrap();
    assert_eq!(export_undo.restored_files, 1);
    assert!(!exported_file.exists());

    // 7. Read-only mode also blocks undo; unlocking restores the cover import bytes.
    manager2
        .set_write_mode(LibraryWriteMode::ReadOnly)
        .await
        .unwrap();
    let locked_undo = editor2.undo_last(None).await.unwrap_err();
    assert!(matches!(locked_undo, CoreError::PolicyViolation(_)));
    manager2
        .set_write_mode(LibraryWriteMode::ApprovalRequired)
        .await
        .unwrap();
    let cover_undo = editor2.undo_last(None).await.unwrap();
    assert_eq!(cover_undo.restored_files, 1);
    assert_eq!(std::fs::read(&file).unwrap(), before_cover);
    assert!(editor2.inspect_cover(&file).unwrap().is_none());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_mutation_hash_validation_and_backup_prune() {
    let db = Arc::new(SqliteDb::connect_in_memory().await.unwrap());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let root = TempDir::new().unwrap();
    let backup_temp = TempDir::new().unwrap();
    let backup_root = backup_temp.path().join("backups");
    register_root(&db, root.path(), true).await;

    let manager = Arc::new(MutationManager::new(
        metadata.clone(),
        db.clone(),
        backup_root.clone(),
    ));
    manager
        .set_write_mode(LibraryWriteMode::ApprovalRequired)
        .await
        .unwrap();
    let editor = TagEditorService::new(metadata.clone(), manager.clone());

    let file = copy_fixture("sample.flac", root.path());
    let mut set_fields = std::collections::BTreeMap::new();
    set_fields.insert("GENRE".to_string(), "Ambient".to_string());
    let patch = BatchTagPatch {
        file_paths: vec![file.clone()],
        set_fields: set_fields.clone(),
        remove_fields: vec![],
    };

    // 1. Same size + mtime but different bytes must still be rejected by the hash check.
    let preview = editor.preview_patch(&patch).await.unwrap();
    let original_bytes = std::fs::read(&file).unwrap();
    let original_modified = std::fs::metadata(&file).unwrap().modified().unwrap();
    let mut mutated = original_bytes.clone();
    mutated[16] ^= 0x55;
    std::fs::write(&file, &mutated).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(original_modified)
        .unwrap();
    assert_eq!(
        std::fs::metadata(&file).unwrap().len(),
        u64::try_from(original_bytes.len()).unwrap()
    );
    let err = editor.apply_patch(preview.plan_id, None).await.unwrap_err();
    assert!(matches!(err, CoreError::PolicyViolation(_)));
    assert_eq!(std::fs::read(&file).unwrap(), mutated);
    assert_eq!(
        manager.get_plan(preview.plan_id).await.unwrap().0.status,
        "failed"
    );
    assert!(
        !backup_root.join(preview.plan_id.to_string()).exists(),
        "failed hash validation must not leave a backup directory"
    );

    // Restore bytes and apply a fresh plan; prune(0) expires applied plans and cleans staging.
    std::fs::write(&file, &original_bytes).unwrap();
    let preview2 = editor.preview_patch(&patch).await.unwrap();
    let report = editor.apply_patch(preview2.plan_id, None).await.unwrap();
    assert_eq!(report.updated_files, 1);
    let plan_dir = backup_root.join(preview2.plan_id.to_string());
    assert!(plan_dir.is_dir());
    assert_eq!(
        metadata
            .read_track_metadata(&file)
            .unwrap()
            .genre
            .as_deref(),
        Some("Ambient")
    );

    let staging = backup_root.join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    let staged = staging.join("orphan-cover.png");
    std::fs::write(&staged, b"orphan").unwrap();

    let prune = manager.prune_backups(0).await.unwrap();
    assert!(prune.pruned_plan_dirs >= 1);
    assert!(prune.pruned_staged_files >= 1);
    assert!(prune.bytes_freed > 0);
    assert!(!plan_dir.exists());
    assert!(!staged.exists());
    let (expired, files) = manager.get_plan(preview2.plan_id).await.unwrap();
    assert_eq!(expired.status, "expired");
    assert!(files.iter().all(|file| file.backup_path.is_none()));
    let undo_err = manager.undo_plan(preview2.plan_id, None).await.unwrap_err();
    assert!(matches!(undo_err, CoreError::InvalidInput(_)));
}
