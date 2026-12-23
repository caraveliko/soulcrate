//! Verificación de re-lectura dentro de `apply_plan` (spec 2026-12-23 §4.2,
//! lote D): tras cada escritura de tags, los campos pretendidos se comparan
//! con lo leído; un mismatch restaura ESE fichero desde su backup (misma
//! primitiva que `undo_plan`), lo marca fallido, añade el error al informe y
//! el lote continúa con los demás ficheros (spec §6).

use pretty_assertions::assert_eq;
use soulcrate_core::{
    AudioFileMetadata, BatchTagPatch, CoreError, CoreResult, EditableTags, LibraryRepository,
    LibraryWriteMode, MetadataStore,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LoftyMetadataStore, MutationManager, TagEditorService};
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
    db.touch_library_root(&root_path, chrono::Utc::now())
        .await?;
    db.set_library_root_write_enabled(&root_path, true).await?;
    Ok(())
}

/// Decorador de test: delega todo en el store real pero, tras la primera
/// escritura (`apply_tag_patch`), corrompe la re-lectura de `corrupt_path`
/// insertando un TITLE falso. Simula un fichero cuya escritura no quedó como
/// se pretendía. Nota: corrompe la clave real "TITLE" (mayúsculas), que es la
/// clave canónica con la que el editor escribe y `verify_written_fields`
/// compara, sin normalizar.
struct CorruptAfterWrite {
    inner: Arc<dyn MetadataStore>,
    corrupt_path: PathBuf,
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
        if path == self.corrupt_path && self.wrote.load(Ordering::SeqCst) {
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

fn title_of(
    store: LoftyMetadataStore,
    path: &Path,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    Ok(store
        .read_extended_tags(path)?
        .get("TITLE")
        .map(|v| v.join("; ")))
}

#[tokio::test]
async fn mismatch_restaura_el_fichero_y_continua_el_lote() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = TempDir::new()?;
    let f1 = copy_fixture_as("sample.flac", "01 - A.flac", dir.path())?;
    let f2 = copy_fixture_as("sample.flac", "02 - B.flac", dir.path())?;

    let db = SqliteDb::connect_in_memory().await?;
    register_root_writable(&db, dir.path()).await?;

    let real: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let corrupt: Arc<dyn MetadataStore> = Arc::new(CorruptAfterWrite {
        inner: real.clone(),
        corrupt_path: f2.clone(),
        wrote: AtomicBool::new(false),
    });

    let backup_dir = std::env::temp_dir().join(format!("soulcrate-verify-test-{}", Uuid::new_v4()));
    let mutations = Arc::new(MutationManager::new(
        corrupt.clone(),
        Arc::new(db.clone()),
        backup_dir.clone(),
    ));
    mutations
        .set_write_mode(LibraryWriteMode::ApprovalRequired)
        .await?;
    let editor = TagEditorService::new(corrupt, mutations.clone());

    let mut set = BTreeMap::new();
    set.insert("TITLE".to_string(), "New Title".to_string());
    let patches = vec![(f1.clone(), set.clone()), (f2.clone(), set)];
    let created = editor
        .plan_per_file_patches("tag_patch", "test verificación", &patches, None)
        .await?;
    let report = editor.apply_patch(created.plan_id, None).await?;

    // f1 se aplica; f2 falla la verificación: error en el informe, lote continúa.
    assert_eq!(report.updated_files, 1);
    assert_ne!(report.errors, [] as [String; 0]);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("02 - B.flac") && e.contains("VALOR CORRUPTO")),
        "errores: {:?}",
        report.errors
    );

    // Con el store REAL: f1 tiene el valor nuevo; f2 volvió al original.
    let store = LoftyMetadataStore;
    assert_eq!(title_of(store, &f1)?.as_deref(), Some("New Title"));
    assert_eq!(title_of(store, &f2)?.as_deref(), Some("Track One"));

    // Registro por fichero: f1 applied, f2 failed; el backup no se borra.
    let (plan, files) = db
        .get_mutation_plan(created.plan_id)
        .await?
        .ok_or("plan no encontrado")?;
    assert_eq!(plan.status, "applied");
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].status, "applied");
    assert_eq!(files[1].status, "failed");
    let plan_dir = backup_dir.join(created.plan_id.to_string());
    assert!(plan_dir.is_dir());
    assert_eq!(std::fs::read_dir(&plan_dir)?.count(), 2);

    // undo_plan sigue siendo coherente: restaura f1 (y f2, ya intacto) sin errores.
    let undo = mutations.undo_plan(created.plan_id, None).await?;
    assert_eq!(undo.errors, [] as [String; 0]);
    assert_eq!(undo.restored_files, 2);
    assert_eq!(title_of(store, &f1)?.as_deref(), Some("Track One"));
    assert_eq!(title_of(store, &f2)?.as_deref(), Some("Track One"));
    let (plan, _) = db
        .get_mutation_plan(created.plan_id)
        .await?
        .ok_or("plan no encontrado")?;
    assert_eq!(plan.status, "undone");
    Ok(())
}

#[tokio::test]
async fn apply_feliz_verifica_sin_errores() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let file = copy_fixture_as("sample.flac", "sample.flac", dir.path())?;

    let db = SqliteDb::connect_in_memory().await?;
    register_root_writable(&db, dir.path()).await?;
    let real: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let backup_dir = std::env::temp_dir().join(format!("soulcrate-verify-test-{}", Uuid::new_v4()));
    let mutations = Arc::new(MutationManager::new(
        real.clone(),
        Arc::new(db.clone()),
        backup_dir,
    ));
    mutations
        .set_write_mode(LibraryWriteMode::ApprovalRequired)
        .await?;
    let editor = TagEditorService::new(real.clone(), mutations.clone());

    let mut set = BTreeMap::new();
    set.insert("TITLE".to_string(), "Clean Title".to_string());
    set.insert("GENRE".to_string(), "Post-Punk".to_string());
    let preview = editor
        .preview_patch(&BatchTagPatch {
            file_paths: vec![file.clone()],
            set_fields: set,
            remove_fields: Vec::new(),
        })
        .await?;
    let report = editor.apply_patch(preview.plan_id, None).await?;

    assert_eq!(report.errors, [] as [String; 0]);
    assert_eq!(report.updated_files, 1);
    let store = LoftyMetadataStore;
    assert_eq!(title_of(store, &file)?.as_deref(), Some("Clean Title"));
    let tags = store.read_extended_tags(&file)?;
    assert_eq!(
        tags.get("GENRE").map(|v| v.join("; ")).as_deref(),
        Some("Post-Punk")
    );
    let (plan, files) = db
        .get_mutation_plan(preview.plan_id)
        .await?
        .ok_or("plan no encontrado")?;
    assert_eq!(plan.status, "applied");
    assert_eq!(files[0].status, "applied");
    Ok(())
}

#[tokio::test]
async fn apply_sin_write_mode_devuelve_policy_violation() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = TempDir::new()?;
    let file = copy_fixture_as("sample.flac", "sample.flac", dir.path())?;
    let original = std::fs::read(&file)?;

    let db = SqliteDb::connect_in_memory().await?;
    let real: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let backup_dir = std::env::temp_dir().join(format!("soulcrate-verify-test-{}", Uuid::new_v4()));
    // Write-mode por defecto: read_only.
    let mutations = Arc::new(MutationManager::new(
        real.clone(),
        Arc::new(db.clone()),
        backup_dir,
    ));
    let editor = TagEditorService::new(real, mutations);

    let mut set = BTreeMap::new();
    set.insert("TITLE".to_string(), "New Title".to_string());
    let preview = editor
        .preview_patch(&BatchTagPatch {
            file_paths: vec![file.clone()],
            set_fields: set,
            remove_fields: Vec::new(),
        })
        .await?;
    let err = editor
        .apply_patch(preview.plan_id, None)
        .await
        .err()
        .ok_or("apply_patch debía fallar en modo solo lectura")?;
    assert!(matches!(err, CoreError::PolicyViolation(_)));
    assert_eq!(std::fs::read(&file)?, original);
    Ok(())
}
