//! Coherencia undo↔incidencias (lote N3): deshacer una corrección de salud
//! de tags (plan `tag_health`) debe reabrir las incidencias que el defecto
//! restaurado vuelve a crear.
//!
//! Flujo completo sobre una raíz temporal (NUNCA el NAS): fixture copiado y
//! sembrado con TITLE sucio → scan HTTP → `run_instant` detecta R08 →
//! `propose_fix` → `apply_fix` (write-mode `approval_required` + raíz
//! escribible) → incidencia RESOLVED → undo HTTP → audit instantáneo
//! disparado por el handler → incidencia OPEN otra vez con la misma huella.
//!
//! El daemon no expone endpoints HTTP de audit (la salud de tags es
//! desktop-only, ver `crates/ui/src/lib/api/audit.ts`): el test maneja
//! `TagAudit` a través de `DaemonState.audit`, la MISMA instancia que usa el
//! handler de undo, y el paso de reapertura se observa sin que el test
//! ejecute ningún audit adicional tras el undo.

use pretty_assertions::assert_eq;
use soulcrate_core::{
    AuditIssueFilter, EditableTags, EntityKind, EventBus, IssueStatus, MetadataStore,
    MutationUndoReport, TagIssue, ports::AuditRepository,
};
use soulcrate_daemon::build_router;
use soulcrate_db::SqliteDb;
use soulcrate_library::LoftyMetadataStore;
use std::path::{Path, PathBuf};
use tokio::net::TcpListener;

use crate::common::*;

const DIRTY_TITLE: &str = "  Dirty   Title  ";
const CLEAN_TITLE: &str = "Dirty Title";

fn fixture_flac() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("sample.flac")
}

/// Copia el fixture a la raíz temporal y siembra el TITLE sucio (defecto
/// R08). El resto de la identidad queda limpia para que la única R08 abierta
/// sea el título de la pista.
fn seed_dirty_track(dir: &Path) -> PathBuf {
    let track_path = dir.join("01 - sample.flac");
    std::fs::copy(fixture_flac(), &track_path).unwrap();
    LoftyMetadataStore
        .write_track_metadata(
            &track_path,
            &EditableTags {
                title: Some(DIRTY_TITLE.to_string()),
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
    track_path
}

fn title_on_disk(path: &Path) -> String {
    LoftyMetadataStore
        .read_extended_tags(path)
        .unwrap()
        .get("TITLE")
        .map(|v| v.join("; "))
        .unwrap_or_default()
}

async fn open_r08(db: &SqliteDb) -> Vec<TagIssue> {
    db.list_issues(&AuditIssueFilter {
        status: Some(IssueStatus::Open),
        limit: 100,
        offset: 0,
        ..Default::default()
    })
    .await
    .unwrap()
    .into_iter()
    .filter(|i| i.rule_id == "R08")
    .collect()
}

#[tokio::test]
async fn undo_de_tag_health_reabre_la_incidencia() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state(db, bus);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = build_router(state.clone());
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    let dir = tempfile::TempDir::new().unwrap();
    let track_path = seed_dirty_track(dir.path());

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    unlock_writes(&client, &base).await;
    add_writable_root(&client, &base, dir.path()).await;

    // 1. Scan HTTP: la pista queda indexada con el título sucio.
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

    // 2. Audit instantáneo: exactamente una R08 abierta (título con espacios
    //    basura) sobre la pista recién indexada.
    let run = state.audit.run_instant().await.unwrap();
    assert!(run.issues_found >= 1);
    assert!(run.finished_at.is_some());
    let detected = open_r08(&state.db).await;
    assert_eq!(detected.len(), 1);
    let issue = detected.into_iter().next().unwrap();
    assert_eq!(issue.status, IssueStatus::Open);
    assert_eq!(issue.entity_kind, EntityKind::Track);

    // 3. Propuesta + aplicación (flujo sagrado): fichero limpio en disco,
    //    plan definitivo `tag_health` aplicado e incidencia RESOLVED.
    let proposal_id = state.audit.propose_fix(&[issue.id]).await.unwrap();
    let report = state.audit.apply_fix(proposal_id).await.unwrap();
    assert_eq!(report.errors, [] as [String; 0]);
    assert_eq!(report.updated_files, 1);
    assert_eq!(title_on_disk(&track_path), CLEAN_TITLE);

    let (plan, _) = state.mutations.get_plan(report.plan_id).await.unwrap();
    assert_eq!(plan.kind, "tag_health");
    assert_eq!(plan.status, "applied");

    let resolved = state.db.get_issues(&[issue.id]).await.unwrap();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].status, IssueStatus::Resolved);
    assert!(resolved[0].resolved_at.is_some());

    // 4. Undo por HTTP: restaura el fichero defectuoso y el handler dispara
    //    run_instant() (lote N3) antes de responder.
    let undo: MutationUndoReport = client
        .post(format!(
            "{base}/api/library/mutations/{}/undo",
            report.plan_id
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(undo.errors, [] as [String; 0]);
    assert_eq!(undo.restored_files, 1);
    assert_eq!(undo.plan_id, Some(report.plan_id));
    assert_eq!(title_on_disk(&track_path), DIRTY_TITLE);

    // 5. Sin ejecutar ningún audit adicional en el test: la MISMA incidencia
    //    (misma huella, mismo id de fila) vuelve a estar OPEN porque el
    //    upsert por huella del run disparado por el handler la reabrió.
    let reopened = state.db.get_issues(&[issue.id]).await.unwrap();
    assert_eq!(reopened.len(), 1);
    assert_eq!(reopened[0].status, IssueStatus::Open);
    assert!(reopened[0].resolved_at.is_none());
    assert_eq!(reopened[0].fingerprint, issue.fingerprint);
    let still_open = open_r08(&state.db).await;
    assert_eq!(still_open.len(), 1);
    assert_eq!(still_open[0].id, issue.id);

    // `dir` (TempDir) se limpia al caer el test; los backups viven en el
    // directorio temporal del harness (common.rs), nunca junto al fixture.
}
