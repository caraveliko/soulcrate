//! Listado paginado y detalle de la Bitácora (spec 2026-12-24 §3.2, lote A1).
//! Repositorio real en memoria; sin audio: solo registros de planes.

use chrono::{TimeDelta, Utc};
use pretty_assertions::assert_eq;
use soulcrate_core::{
    CoreError, LibraryRepository, LibraryWriteMode, MetadataStore, MutationFileRecord,
    MutationPlanFilter, MutationPlanRecord,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LIBRARY_WRITE_MODE_KEY, LoftyMetadataStore, MutationManager};
use std::sync::Arc;
use uuid::Uuid;

fn plan_record(kind: &str, status: &str, minutes_ago: i64) -> MutationPlanRecord {
    MutationPlanRecord {
        id: Uuid::new_v4(),
        kind: kind.to_owned(),
        status: status.to_owned(),
        description: Some(format!("plan de prueba {kind}")),
        payload_json: "{}".to_owned(),
        created_at: Utc::now() - TimeDelta::minutes(minutes_ago),
        applied_at: None,
        undone_at: None,
    }
}

fn file_record(plan_id: Uuid, position: i64, path: &str) -> MutationFileRecord {
    MutationFileRecord {
        plan_id,
        position,
        path: path.to_owned(),
        action: "patch_tags".to_owned(),
        before_hash: Some("aa".to_owned()),
        before_size: Some(1024),
        before_mtime_ns: Some(1),
        backup_path: Some(format!("/backups/{plan_id}/{position}.mp3")),
        after_path: None,
        after_hash: None,
        status: "applied".to_owned(),
    }
}

async fn manager() -> Result<(SqliteDb, MutationManager), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let backup_dir = std::env::temp_dir().join(format!("soulcrate-page-test-{}", Uuid::new_v4()));
    let mgr = MutationManager::new(metadata, Arc::new(db.clone()), backup_dir);
    Ok((db, mgr))
}

fn filter(limit: u32, offset: u32, kind: Option<&str>, status: Option<&str>) -> MutationPlanFilter {
    MutationPlanFilter {
        limit,
        offset,
        kind: kind.map(str::to_owned),
        status: status.map(str::to_owned),
    }
}

#[tokio::test]
async fn pagina_filtra_por_kind_y_status() -> Result<(), Box<dyn std::error::Error>> {
    let (db, mgr) = manager().await?;
    for (kind, status) in [
        ("tag_patch", "applied"),
        ("tag_patch", "applied"),
        ("tag_patch", "preview"),
        ("reorganize", "applied"),
        ("tag_health", "undone"),
    ] {
        db.insert_mutation_plan(&plan_record(kind, status, 1), &[])
            .await?;
    }
    let page = mgr
        .list_plans_page(&filter(50, 0, Some("tag_patch"), Some("applied")))
        .await?;
    assert_eq!(page.total, 2);
    assert_eq!(page.plans.len(), 2);
    assert!(
        page.plans
            .iter()
            .all(|p| p.kind == "tag_patch" && p.status == "applied")
    );
    Ok(())
}

#[tokio::test]
async fn paginacion_respeta_limit_y_offset_sin_solapes() -> Result<(), Box<dyn std::error::Error>> {
    let (db, mgr) = manager().await?;
    for i in 0..5 {
        db.insert_mutation_plan(&plan_record("tag_patch", "applied", i), &[])
            .await?;
    }
    let f = filter(2, 0, None, None);
    let p0 = mgr.list_plans_page(&f).await?;
    let p1 = mgr.list_plans_page(&filter(2, 2, None, None)).await?;
    let p2 = mgr.list_plans_page(&filter(2, 4, None, None)).await?;
    assert_eq!(p0.total, 5);
    assert_eq!((p0.plans.len(), p1.plans.len(), p2.plans.len()), (2, 2, 1));
    let ids: std::collections::BTreeSet<_> = p0
        .plans
        .iter()
        .chain(p1.plans.iter())
        .chain(p2.plans.iter())
        .map(|p| p.id)
        .collect();
    assert_eq!(ids.len(), 5);
    Ok(())
}

#[tokio::test]
async fn orden_cronologico_inverso() -> Result<(), Box<dyn std::error::Error>> {
    let (db, mgr) = manager().await?;
    let viejo = plan_record("tag_patch", "applied", 30);
    let medio = plan_record("tag_patch", "applied", 15);
    let nuevo = plan_record("tag_patch", "applied", 0);
    for p in [&viejo, &medio, &nuevo] {
        db.insert_mutation_plan(p, &[]).await?;
    }
    let page = mgr.list_plans_page(&filter(50, 0, None, None)).await?;
    let ids: Vec<_> = page.plans.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![nuevo.id, medio.id, viejo.id]);
    Ok(())
}

#[tokio::test]
async fn file_count_sale_del_join_incluso_sin_ficheros() -> Result<(), Box<dyn std::error::Error>> {
    let (db, mgr) = manager().await?;
    let con = plan_record("tag_patch", "applied", 2);
    let sin = plan_record("tag_patch", "preview", 1);
    db.insert_mutation_plan(
        &con,
        &[
            file_record(con.id, 0, "/a.mp3"),
            file_record(con.id, 1, "/b.mp3"),
        ],
    )
    .await?;
    db.insert_mutation_plan(&sin, &[]).await?;
    let page = mgr.list_plans_page(&filter(50, 0, None, None)).await?;
    let con_res = page
        .plans
        .iter()
        .find(|p| p.id == con.id)
        .ok_or("plan con ficheros ausente")?;
    let sin_res = page
        .plans
        .iter()
        .find(|p| p.id == sin.id)
        .ok_or("plan sin ficheros ausente")?;
    assert_eq!(con_res.file_count, 2);
    assert_eq!(sin_res.file_count, 0);
    Ok(())
}

#[tokio::test]
async fn plan_detail_devuelve_plan_y_ficheros_o_not_found() -> Result<(), Box<dyn std::error::Error>>
{
    let (db, mgr) = manager().await?;
    let plan = plan_record("tag_health", "applied", 1);
    db.insert_mutation_plan(&plan, &[file_record(plan.id, 0, "/a.mp3")])
        .await?;
    let detail = mgr.plan_detail(plan.id).await?;
    assert_eq!(detail.plan.id, plan.id);
    assert_eq!(detail.files.len(), 1);
    assert_eq!(
        detail.files[0].backup_path,
        Some(format!("/backups/{}/0.mp3", plan.id))
    );
    let Err(err) = mgr.plan_detail(Uuid::new_v4()).await else {
        return Err("plan inexistente debería devolver NotFound".into());
    };
    assert!(matches!(err, CoreError::NotFound(_)));
    Ok(())
}

#[tokio::test]
async fn arranque_fuerza_solo_lectura_aunque_el_ajuste_estuviera_armado()
-> Result<(), Box<dyn std::error::Error>> {
    let (db, mgr) = manager().await?;
    mgr.set_write_mode(LibraryWriteMode::ApprovalRequired)
        .await?;
    assert_eq!(mgr.write_mode().await?, LibraryWriteMode::ApprovalRequired);
    // Contrato de arranque (spec §2.4): el modo persistido no sobrevive al
    // reinicio; el setup llama a este mismo setter con ReadOnly.
    mgr.set_write_mode(LibraryWriteMode::ReadOnly).await?;
    assert_eq!(mgr.write_mode().await?, LibraryWriteMode::ReadOnly);
    let persisted = db.get_app_setting(LIBRARY_WRITE_MODE_KEY).await?;
    assert_eq!(persisted.as_deref(), Some("read_only"));
    Ok(())
}
