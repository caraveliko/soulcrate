//! Ciclo completo de corrección (spec 2026-12-23 §4.2, lote D): incidencia
//! sembrada → `propose_fix` → `preview_fix` → `apply_fix` con verificación de
//! re-lectura. Las incidencias solo se resuelven si el informe de aplicación
//! no tiene errores; sin write-mode, `apply_fix` devuelve `PolicyViolation`.

use chrono::Utc;
use pretty_assertions::assert_eq;
use soulcrate_core::{
    Album, AudioFileMetadata, AuditIssueFilter, CoreError, CoreResult, EditableTags, EventBus,
    IssueStatus, LibraryRepository, LibraryWriteMode, MetadataStore, Tag, TagIssue, Track,
    normalize_key, ports::AuditRepository,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LoftyMetadataStore, MutationManager, TagAudit, TagEditorService};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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

async fn register_root_writable(
    db: &SqliteDb,
    root: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let root_path = soulcrate_core::normalize_library_root(root);
    db.touch_library_root(&root_path, Utc::now()).await?;
    db.set_library_root_write_enabled(&root_path, true).await?;
    Ok(())
}

/// `TagAudit` en modo solo lectura (por defecto): propose/preview funcionan,
/// apply debe rechazar.
fn build_audit_readonly(db: &SqliteDb) -> TagAudit {
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let backup_dir = std::env::temp_dir().join(format!("soulcrate-apply-test-{}", Uuid::new_v4()));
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

/// `TagAudit` con escritura desbloqueada; devuelve también el directorio de
/// backups para poder assertear sobre él.
async fn build_audit_writable(
    db: &SqliteDb,
    metadata: Arc<dyn MetadataStore>,
) -> Result<(TagAudit, PathBuf), Box<dyn std::error::Error>> {
    let backup_dir = std::env::temp_dir().join(format!("soulcrate-apply-test-{}", Uuid::new_v4()));
    let mutations = Arc::new(MutationManager::new(
        metadata.clone(),
        Arc::new(db.clone()),
        backup_dir.clone(),
    ));
    mutations
        .set_write_mode(LibraryWriteMode::ApprovalRequired)
        .await?;
    let editor = Arc::new(TagEditorService::new(metadata.clone(), mutations));
    Ok((
        TagAudit::new(
            Arc::new(db.clone()),
            editor,
            metadata,
            Arc::new(EventBus::new(64)),
        ),
        backup_dir,
    ))
}

/// Decorador de test: delega en el store real pero, tras la primera escritura
/// (`apply_tag_patch`), corrompe cualquier re-lectura insertando un TITLE
/// falso. Fuerza el camino de fallo de la verificación de re-lectura (§4.2).
struct CorruptAfterWrite {
    inner: Arc<dyn MetadataStore>,
    wrote: AtomicBool,
}

impl MetadataStore for CorruptAfterWrite {
    fn read_track_metadata(&self, path: &Path) -> CoreResult<AudioFileMetadata> {
        self.inner.read_track_metadata(path)
    }

    fn write_track_metadata(&self, path: &Path, tags: &EditableTags) -> CoreResult<()> {
        self.inner.write_track_metadata(path, tags)
    }

    fn embed_cover_art(&self, path: &Path, image_bytes: &[u8], mime: &str) -> CoreResult<()> {
        self.inner.embed_cover_art(path, image_bytes, mime)
    }

    fn read_extended_tags(&self, path: &Path) -> CoreResult<BTreeMap<String, Vec<String>>> {
        let mut tags = self.inner.read_extended_tags(path)?;
        if self.wrote.load(Ordering::SeqCst) {
            tags.insert("TITLE".to_string(), vec!["VALOR CORRUPTO".to_string()]);
        }
        Ok(tags)
    }

    fn apply_tag_patch(
        &self,
        path: &Path,
        set_fields: &BTreeMap<String, String>,
        remove_fields: &[String],
    ) -> CoreResult<()> {
        self.inner
            .apply_tag_patch(path, set_fields, remove_fields)?;
        self.wrote.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn read_cover_art(&self, path: &Path) -> CoreResult<Option<(Vec<u8>, String)>> {
        self.inner.read_cover_art(path)
    }

    fn remove_cover_art(&self, path: &Path) -> CoreResult<()> {
        self.inner.remove_cover_art(path)
    }
}

fn clean_album(root: &str) -> Album {
    let now = Utc::now();
    Album {
        id: Uuid::from_u128(600),
        album_artist: "Test Artist".to_string(),
        title: "Test Album".to_string(),
        normalized_key: normalize_key("Test Artist", "Test Album"),
        year: Some(2024),
        release_date: Some("2024-01-01".to_string()),
        format: "FLAC".to_string(),
        is_lossless: true,
        total_discs: 1,
        total_tracks: 1,
        total_duration_ms: 240_000,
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

/// Siembra BD + fichero con TITLE sucio (R08 real de fichero y de BD).
async fn seed_dirty(
    dir: &TempDir,
) -> Result<(SqliteDb, PathBuf, TagIssue), Box<dyn std::error::Error>> {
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

    let audit = build_audit_readonly(&db);
    audit.run_instant().await?;
    let issue = only(open_issues(&db, "R08").await?, "R08")?;
    Ok((db, file, issue))
}

#[tokio::test]
async fn apply_fix_ciclo_completo_resuelve_incidencia() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let (db, file, issue) = seed_dirty(&dir).await?;
    register_root_writable(&db, dir.path()).await?;
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let (audit, backup_dir) = build_audit_writable(&db, metadata).await?;

    // propose → preview → apply (flujo sagrado, spec §4.2).
    let proposal_id = audit.propose_fix(&[issue.id]).await?;
    let preview = audit.preview_fix(proposal_id).await?;
    assert_eq!(preview.items.len(), 1);
    assert_eq!(preview.items[0].changes[0].field, "TITLE");
    assert_eq!(
        preview.items[0].changes[0].after.as_deref(),
        Some("Dirty Title")
    );

    let report = audit.apply_fix(proposal_id).await?;
    assert_eq!(report.errors, [] as [String; 0]);
    assert_eq!(report.updated_files, 1);

    // El informe lleva el id del plan definitivo (spec 2026-12-24 §3.5):
    // la Bitácora enlaza directamente desde la tarjeta de salud.
    let (plan, _files) = db
        .get_mutation_plan(report.plan_id)
        .await?
        .ok_or("el plan_id del informe debe existir en BD")?;
    assert_eq!(plan.kind, "tag_health");

    // Tag corregido en disco (verificado por la re-lectura dentro de apply).
    let store = LoftyMetadataStore;
    let tags = store.read_extended_tags(&file)?;
    assert_eq!(
        tags.get("TITLE").map(|v| v.join("; ")).as_deref(),
        Some("Dirty Title")
    );

    // Incidencia resuelta.
    let issues = db.get_issues(&[issue.id]).await?;
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].status, IssueStatus::Resolved);
    assert!(issues[0].resolved_at.is_some());

    // Backup en el directorio de backups del test, no junto al fuente.
    let plans = db.list_mutation_plans(50).await?;
    let plan = plans
        .iter()
        .find(|p| p.kind == "tag_health")
        .ok_or("no hay plan tag_health")?;
    assert_eq!(plan.status, "applied");
    let plan_dir = backup_dir.join(plan.id.to_string());
    assert!(plan_dir.is_dir());
    assert_eq!(std::fs::read_dir(&plan_dir)?.count(), 1);
    assert!(!backup_dir.starts_with(dir.path()));
    Ok(())
}

#[tokio::test]
async fn apply_fix_con_errores_no_resuelve_incidencias() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let (db, file, issue) = seed_dirty(&dir).await?;
    register_root_writable(&db, dir.path()).await?;

    let real: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let corrupt: Arc<dyn MetadataStore> = Arc::new(CorruptAfterWrite {
        inner: real,
        wrote: AtomicBool::new(false),
    });
    let (audit, _backup_dir) = build_audit_writable(&db, corrupt).await?;

    let proposal_id = audit.propose_fix(&[issue.id]).await?;
    let report = audit.apply_fix(proposal_id).await?;

    // apply_fix devuelve Ok con errores por fichero; la incidencia NO se resuelve.
    assert_ne!(report.errors, [] as [String; 0]);
    assert_eq!(report.updated_files, 0);
    let issues = db.get_issues(&[issue.id]).await?;
    assert_eq!(issues[0].status, IssueStatus::Open);

    // El fichero quedó restaurado con su valor sucio original.
    let store = LoftyMetadataStore;
    let tags = store.read_extended_tags(&file)?;
    assert_eq!(
        tags.get("TITLE").map(|v| v.join("; ")).as_deref(),
        Some("  Dirty   Title  ")
    );
    Ok(())
}

#[tokio::test]
async fn apply_fix_sin_write_mode_devuelve_policy_violation()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let (db, file, issue) = seed_dirty(&dir).await?;
    let original = std::fs::read(&file)?;
    let audit = build_audit_readonly(&db);

    let proposal_id = audit.propose_fix(&[issue.id]).await?;
    let err = audit
        .apply_fix(proposal_id)
        .await
        .err()
        .ok_or("apply_fix debía fallar en modo solo lectura")?;
    assert!(matches!(err, CoreError::PolicyViolation(_)));
    assert_eq!(std::fs::read(&file)?, original);
    let issues = db.get_issues(&[issue.id]).await?;
    assert_eq!(issues[0].status, IssueStatus::Open);
    Ok(())
}

#[tokio::test]
async fn apply_fix_propuesta_vacia_invalid_input() -> Result<(), Box<dyn std::error::Error>> {
    // R04 con nombres ambiguos → propuesta sin parches (mismo escenario que
    // tag_health_proposals): apply_fix debe rechazarla antes de tocar nada.
    let db = SqliteDb::connect_in_memory().await?;
    let root = "/music/Test Artist/Test Album [FLAC]";
    let album = clean_album(root);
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

    let audit = build_audit_readonly(&db);
    audit.run_instant().await?;
    let r04 = only(open_issues(&db, "R04").await?, "R04")?;
    let proposal_id = audit.propose_fix(&[r04.id]).await?;

    let err = audit
        .apply_fix(proposal_id)
        .await
        .err()
        .ok_or("apply_fix debía fallar con la propuesta vacía")?;
    assert!(matches!(err, CoreError::InvalidInput(_)));
    Ok(())
}
