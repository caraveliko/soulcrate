//! Integración de propuestas mecánicas (spec 2026-12-23, lote C):
//! `propose_fix` fusiona fixers con precedencia y `preview_fix` muestra el
//! diff before→after. Ambos son de SOLO LECTURA: no requieren write-mode
//! (el apply llega en el lote D) y no modifican los ficheros.

use chrono::Utc;
use pretty_assertions::assert_eq;
use soulcrate_core::{
    Album, AuditIssueFilter, AuditSeverity, CoreError, EntityKind, EventBus, IssueStatus,
    LibraryRepository, MetadataStore, Tag, TagIssue, Track, normalize_key, ports::AuditRepository,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LoftyMetadataStore, MutationManager, TagAudit, TagEditorService};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use uuid::Uuid;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

fn copy_fixture_as(
    name: &str,
    new_name: &str,
    dest_dir: &Path,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dst = dest_dir.join(new_name);
    std::fs::copy(fixtures_dir().join(name), &dst)?;
    Ok(dst)
}

/// `TagAudit` con editor real sobre `LoftyMetadataStore` y write-mode por
/// defecto (`read_only`): propose/preview no deben necesitar más permiso.
fn build_audit(db: &SqliteDb) -> TagAudit {
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let backup_dir =
        std::env::temp_dir().join(format!("soulcrate-proposals-test-{}", Uuid::new_v4()));
    let mutations = Arc::new(MutationManager::new(
        metadata.clone(),
        Arc::new(db.clone()),
        backup_dir,
    ));
    let editor = Arc::new(TagEditorService::new(metadata.clone(), mutations));
    TagAudit::new(
        Arc::new(db.clone()),
        editor,
        metadata,
        Arc::new(EventBus::new(64)),
    )
}

fn clean_album(root: &str) -> Album {
    let now = Utc::now();
    Album {
        id: Uuid::from_u128(500),
        album_artist: "Test Artist".to_string(),
        title: "Test Album".to_string(),
        normalized_key: normalize_key("Test Artist", "Test Album"),
        year: Some(2024),
        release_date: Some("2024-01-01".to_string()),
        format: "FLAC".to_string(),
        is_lossless: true,
        total_discs: 1,
        total_tracks: 2,
        total_duration_ms: 480_000,
        root_path: root.to_string(),
        cover_path: Some(format!("{root}/cover.jpg")),
        cover_hash: None,
        discogs_release_id: None,
        discogs_master_id: None,
        label: None,
        catalog_number: None,
        match_score: None,
        added_at: now,
        updated_at: now,
    }
}

fn track(album_id: Uuid, id: Uuid, num: i32, title: &str, file_path: &str) -> Track {
    let now = Utc::now();
    Track {
        id,
        album_id,
        disc_number: 1,
        track_number: num,
        title: title.to_string(),
        artist: "Test Artist".to_string(),
        duration_ms: 240_000,
        file_path: file_path.to_string(),
        file_size_bytes: 25_000_000,
        file_mtime_unix: 1_700_000_000,
        xxh3_hash: format!("hash-{id}"),
        codec: "flac".to_string(),
        is_lossless: true,
        sample_rate_hz: 44_100,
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
        integrity_verified_at: None,
        missing_at: None,
        added_at: now,
        updated_at: now,
    }
}

async fn open_issues(
    db: &SqliteDb,
    rule: &str,
) -> Result<Vec<TagIssue>, Box<dyn std::error::Error>> {
    Ok(db
        .list_issues(&AuditIssueFilter {
            status: Some(IssueStatus::Open),
            limit: 100,
            offset: 0,
            ..Default::default()
        })
        .await?
        .into_iter()
        .filter(|i| i.rule_id == rule)
        .collect())
}

/// Exactamente una incidencia; error de test si hay cero o más de una.
fn only(issues: Vec<TagIssue>, ctx: &str) -> Result<TagIssue, Box<dyn std::error::Error>> {
    let mut iter = issues.into_iter();
    let item = iter
        .next()
        .ok_or_else(|| format!("{ctx}: se esperaba una incidencia"))?;
    if iter.next().is_some() {
        return Err(format!("{ctx}: se esperaba UNA sola incidencia").into());
    }
    Ok(item)
}

/// Incidencia R08 fabricada (no deriva de un run) para tests de validación.
fn fabricated_issue() -> TagIssue {
    TagIssue {
        id: Uuid::new_v4(),
        fingerprint: format!("test-{}", Uuid::new_v4()),
        rule_id: "R08".to_string(),
        severity: AuditSeverity::Info,
        entity_kind: EntityKind::Track,
        entity_id: Uuid::from_u128(999),
        evidence_json: serde_json::json!({"field": "title", "value": " x "}).to_string(),
        status: IssueStatus::Open,
        ignore_reason: None,
        detected_at: Utc::now(),
        resolved_at: None,
    }
}

type Patches = Vec<(PathBuf, BTreeMap<String, String>)>;

fn parse_patches(json: &str) -> Result<Patches, Box<dyn std::error::Error>> {
    Ok(serde_json::from_str(json)?)
}

#[tokio::test]
async fn r08_propose_and_preview_are_read_only() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let file = copy_fixture_as("sample.flac", "sample.flac", dir.path())?;
    let store = LoftyMetadataStore;
    let dirty = "  Dirty   Title  ";
    let mut set = BTreeMap::new();
    set.insert("TITLE".to_string(), dirty.to_string());
    store.apply_tag_patch(&file, &set, &[] as &[String])?;

    let db = SqliteDb::connect_in_memory().await?;
    let root = dir.path().to_str().ok_or("ruta de test no UTF-8")?;
    let file_str = file.to_str().ok_or("ruta de fichero no UTF-8")?;
    let album = clean_album(root);
    let tracks = vec![track(album.id, Uuid::from_u128(1), 1, dirty, file_str)];
    db.upsert_album(&album, &tracks, &[] as &[Tag]).await?;

    let audit = build_audit(&db);
    audit.run_instant().await?;
    let r08 = only(open_issues(&db, "R08").await?, "R08")?;

    // propose → preview sin write-mode: ambos son de solo lectura.
    let proposal_id = audit.propose_fix(&[r08.id]).await?;
    let preview = audit.preview_fix(proposal_id).await?;
    assert_eq!(preview.file_count, 1);
    assert_eq!(preview.items.len(), 1);
    let item = &preview.items[0];
    assert_eq!(item.file_path, file_str);
    assert_eq!(item.warning, None);
    assert_eq!(item.changes.len(), 1);
    assert_eq!(item.changes[0].field, "TITLE");
    assert_eq!(item.changes[0].before.as_deref(), Some(dirty));
    assert_eq!(item.changes[0].after.as_deref(), Some("Dirty Title"));

    // La propuesta persistida contiene el parche limpio.
    let (issue_ids, patches_json) = db.load_proposal(proposal_id).await?;
    assert_eq!(issue_ids, vec![r08.id]);
    let patches = parse_patches(&patches_json)?;
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].0, file);
    assert_eq!(
        patches[0].1.get("TITLE").map(String::as_str),
        Some("Dirty Title")
    );

    // El fichero sigue intacto: el preview no escribe.
    let tags = store.read_extended_tags(&file)?;
    assert_eq!(
        tags.get("TITLE").map(|v| v.join("; ")).as_deref(),
        Some(dirty)
    );
    Ok(())
}

#[tokio::test]
async fn r04_numbering_proposed_from_file_names() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let root = "/music/Test Artist/Test Album [FLAC]";
    let album = clean_album(root);
    // Nombres inequívocos (01, 02) pero track_number duplicado en BD → R04.
    let tracks = vec![
        track(
            album.id,
            Uuid::from_u128(1),
            1,
            "A",
            &format!("{root}/01 - A.flac"),
        ),
        track(
            album.id,
            Uuid::from_u128(2),
            1,
            "B",
            &format!("{root}/02 - B.flac"),
        ),
    ];
    db.upsert_album(&album, &tracks, &[] as &[Tag]).await?;

    let audit = build_audit(&db);
    audit.run_instant().await?;
    let r04 = only(open_issues(&db, "R04").await?, "R04")?;

    // La numeración se propone desde los nombres sin leer los ficheros.
    let proposal_id = audit.propose_fix(&[r04.id]).await?;
    let (_, patches_json) = db.load_proposal(proposal_id).await?;
    let patches = parse_patches(&patches_json)?;
    // Solo la pista cuyo número difiere del parseado recibe parche.
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].0, PathBuf::from(format!("{root}/02 - B.flac")));
    assert_eq!(patches[0].1.len(), 1);
    assert_eq!(
        patches[0].1.get("TRACKNUMBER").map(String::as_str),
        Some("2")
    );
    Ok(())
}

#[tokio::test]
async fn r04_ambiguous_names_yield_no_patch() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let root = "/music/Test Artist/Test Album [FLAC]";
    let album = clean_album(root);
    // Nombres sin número parseable → propuesta ambigua: sin parches.
    let tracks = vec![
        track(
            album.id,
            Uuid::from_u128(1),
            1,
            "A",
            &format!("{root}/A.flac"),
        ),
        track(
            album.id,
            Uuid::from_u128(2),
            1,
            "B",
            &format!("{root}/B.flac"),
        ),
    ];
    db.upsert_album(&album, &tracks, &[] as &[Tag]).await?;

    let audit = build_audit(&db);
    audit.run_instant().await?;
    let r04 = only(open_issues(&db, "R04").await?, "R04")?;

    let proposal_id = audit.propose_fix(&[r04.id]).await?;
    let (_, patches_json) = db.load_proposal(proposal_id).await?;
    let patches = parse_patches(&patches_json)?;
    assert_eq!(patches.len(), 0);

    // preview de una propuesta sin parches → InvalidInput.
    let Err(err) = audit.preview_fix(proposal_id).await else {
        return Err("preview_fix debía fallar con la propuesta vacía".into());
    };
    assert!(matches!(err, CoreError::InvalidInput(_)));
    Ok(())
}

#[tokio::test]
async fn merges_text_and_numbering_for_same_file() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let f1 = copy_fixture_as("sample.flac", "01 - A.flac", dir.path())?;
    let f2 = copy_fixture_as("sample.flac", "02 - B.flac", dir.path())?;
    let store = LoftyMetadataStore;
    let dirty = "  Dirty   Title  ";
    let mut set = BTreeMap::new();
    set.insert("TITLE".to_string(), dirty.to_string());
    store.apply_tag_patch(&f2, &set, &[] as &[String])?;

    let root = dir.path().to_str().ok_or("ruta de test no UTF-8")?;
    let f1_str = f1.to_str().ok_or("ruta no UTF-8")?;
    let f2_str = f2.to_str().ok_or("ruta no UTF-8")?;
    let db = SqliteDb::connect_in_memory().await?;
    let album = clean_album(root);
    // t2: título sucio (R08) y numeración duplicada 1,1 (R04).
    let tracks = vec![
        track(album.id, Uuid::from_u128(1), 1, "A", f1_str),
        track(album.id, Uuid::from_u128(2), 1, dirty, f2_str),
    ];
    db.upsert_album(&album, &tracks, &[] as &[Tag]).await?;

    let audit = build_audit(&db);
    audit.run_instant().await?;
    let r04 = only(open_issues(&db, "R04").await?, "R04")?;
    let r08 = only(open_issues(&db, "R08").await?, "R08")?;

    // Una única propuesta fusionada para ambas incidencias.
    let proposal_id = audit.propose_fix(&[r08.id, r04.id]).await?;
    let (issue_ids, patches_json) = db.load_proposal(proposal_id).await?;
    assert_eq!(issue_ids, vec![r08.id, r04.id]);
    let patches = parse_patches(&patches_json)?;
    assert_eq!(patches.len(), 1, "solo el fichero 2 necesita corrección");
    assert_eq!(patches[0].0, f2);
    assert_eq!(patches[0].1.len(), 2);
    assert_eq!(
        patches[0].1.get("TITLE").map(String::as_str),
        Some("Dirty Title")
    );
    assert_eq!(
        patches[0].1.get("TRACKNUMBER").map(String::as_str),
        Some("2")
    );

    // El preview muestra el diff before→after de ambos campos.
    let preview = audit.preview_fix(proposal_id).await?;
    assert_eq!(preview.items.len(), 1);
    let changes = &preview.items[0].changes;
    let title = changes
        .iter()
        .find(|c| c.field == "TITLE")
        .ok_or("el preview no incluye el diff de TITLE")?;
    assert_eq!(title.before.as_deref(), Some(dirty));
    assert_eq!(title.after.as_deref(), Some("Dirty Title"));
    let number = changes
        .iter()
        .find(|c| c.field == "TRACKNUMBER")
        .ok_or("el preview no incluye el diff de TRACKNUMBER")?;
    assert_eq!(number.after.as_deref(), Some("2"));
    Ok(())
}

#[tokio::test]
async fn propose_fix_rejects_empty_unknown_or_not_open() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let audit = build_audit(&db);

    // Selección vacía → InvalidInput.
    let Err(err) = audit.propose_fix(&[] as &[Uuid]).await else {
        return Err("propose_fix sin ids debía fallar".into());
    };
    assert!(matches!(err, CoreError::InvalidInput(_)));

    // Id inexistente → InvalidInput.
    let Err(err) = audit.propose_fix(&[Uuid::new_v4()]).await else {
        return Err("propose_fix con id inexistente debía fallar".into());
    };
    assert!(matches!(err, CoreError::InvalidInput(_)));

    // Incidencia ya resuelta → InvalidInput.
    let resolved = fabricated_issue();
    db.upsert_issue(&resolved).await?;
    db.resolve_issues(&[resolved.id]).await?;
    let Err(err) = audit.propose_fix(&[resolved.id]).await else {
        return Err("propose_fix con incidencia resuelta debía fallar".into());
    };
    assert!(matches!(err, CoreError::InvalidInput(_)));
    Ok(())
}
