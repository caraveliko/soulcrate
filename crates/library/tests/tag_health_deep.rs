//! Integración del audit profundo (spec §2.2, lote E): incremental por lotes
//! de pistas ordenadas por id, pausable con `CancellationToken` y reanudable
//! desde el cursor persistido en `audit_runs.cursor_json`. Los errores por
//! fichero se coleccionan sin abortar el run y el progreso se emite como
//! `AppEvent::AuditProgress` al final de cada lote.

use chrono::Utc;
use pretty_assertions::assert_eq;
use soulcrate_core::{
    Album, AppEvent, AuditIssueFilter, EventBus, IssueStatus, LibraryRepository, MetadataStore,
    Tag, TagIssue, Track, normalize_key, ports::AuditRepository,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LoftyMetadataStore, MutationManager, TagAudit, TagEditorService};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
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

/// Devuelve también el bus para poder suscribirse a `AuditProgress`.
fn build_audit(db: &SqliteDb) -> (TagAudit, EventBus) {
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let bus = EventBus::new(64);
    let backup_dir = std::env::temp_dir().join(format!("soulcrate-deep-test-{}", Uuid::new_v4()));
    let mutations = Arc::new(MutationManager::new(
        metadata.clone(),
        Arc::new(db.clone()),
        backup_dir,
    ));
    let editor = Arc::new(TagEditorService::new(metadata.clone(), mutations));
    let audit = TagAudit::new(
        Arc::new(db.clone()),
        editor,
        metadata,
        Arc::new(bus.clone()),
    );
    (audit, bus)
}

fn album(root: &str) -> Album {
    let now = Utc::now();
    Album {
        id: Uuid::from_u128(900),
        album_artist: "Test Artist".to_string(),
        title: "Deep Album".to_string(),
        normalized_key: normalize_key("Test Artist", "Deep Album"),
        year: Some(2024),
        release_date: Some("2024-01-01".to_string()),
        format: "FLAC".to_string(),
        is_lossless: true,
        total_discs: 1,
        total_tracks: 5,
        total_duration_ms: 1_200_000,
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

fn track(album_id: Uuid, id: Uuid, num: i32, title: &str, file_path: &str, ms: i64) -> Track {
    let now = Utc::now();
    Track {
        id,
        album_id,
        disc_number: 1,
        track_number: num,
        title: title.to_string(),
        artist: "Test Artist".to_string(),
        duration_ms: ms,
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

struct Seeded {
    db: SqliteDb,
    root: String,
    /// Ficheros reales de las pistas 1..4 (la 5 apunta a un fichero ausente).
    files: Vec<PathBuf>,
}

/// 5 pistas con ids deterministas (orden lexicográfico = orden de paginación):
/// 1 limpia; 2 GENRE con mojibake (R09); 3 GENRE con espacios basura (R09);
/// 4 duración BD desviada +10 s (R07); 5 fichero inexistente (error coleccionado).
async fn seed(dir: &TempDir) -> Result<Seeded, Box<dyn std::error::Error>> {
    let store = LoftyMetadataStore;
    let f1 = copy_fixture_as("sample.flac", "01 - Uno.flac", dir.path())?;
    let f2 = copy_fixture_as("sample.flac", "02 - Dos.flac", dir.path())?;
    let f3 = copy_fixture_as("sample.flac", "03 - Tres.flac", dir.path())?;
    let f4 = copy_fixture_as("sample.flac", "04 - Cuatro.flac", dir.path())?;

    let dirty_mojibake = "M\u{c3}\u{ba}sica"; // "MÃºsica" → mojibake de "Música"
    let dirty_spaces = "  Trip  Hop ";
    let mut g2 = BTreeMap::new();
    g2.insert("GENRE".to_string(), dirty_mojibake.to_string());
    store.apply_tag_patch(&f2, &g2, &[] as &[String])?;
    let mut g3 = BTreeMap::new();
    g3.insert("GENRE".to_string(), dirty_spaces.to_string());
    store.apply_tag_patch(&f3, &g3, &[] as &[String])?;

    let real_ms = i64::try_from(store.read_track_metadata(&f1)?.duration_ms)?;

    let db = SqliteDb::connect_in_memory().await?;
    let root = dir.path().to_str().ok_or("ruta de test no UTF-8")?;
    let album_id = Uuid::from_u128(900);
    let str_of = |p: &Path| -> Result<String, Box<dyn std::error::Error>> {
        Ok(p.to_str().ok_or("ruta de fichero no UTF-8")?.to_string())
    };
    let tracks = vec![
        track(
            album_id,
            Uuid::from_u128(1),
            1,
            "Uno",
            &str_of(&f1)?,
            real_ms,
        ),
        track(
            album_id,
            Uuid::from_u128(2),
            2,
            "Dos",
            &str_of(&f2)?,
            real_ms,
        ),
        track(
            album_id,
            Uuid::from_u128(3),
            3,
            "Tres",
            &str_of(&f3)?,
            real_ms,
        ),
        // Duración etiquetada desviada +10 s respecto al fichero real → R07.
        track(
            album_id,
            Uuid::from_u128(4),
            4,
            "Cuatro",
            &str_of(&f4)?,
            real_ms + 10_000,
        ),
        // Fichero ausente → error por fichero, el run no aborta.
        track(
            album_id,
            Uuid::from_u128(5),
            5,
            "Fantasma",
            &format!("{root}/05 - Fantasma.flac"),
            real_ms,
        ),
    ];
    db.upsert_album(&album(root), &tracks, &[] as &[Tag])
        .await?;
    Ok(Seeded {
        db,
        root: root.to_string(),
        files: vec![f1, f2, f3, f4],
    })
}

async fn open_issues(db: &SqliteDb) -> Result<Vec<TagIssue>, Box<dyn std::error::Error>> {
    Ok(db
        .list_issues(&AuditIssueFilter {
            status: Some(IssueStatus::Open),
            limit: 100,
            offset: 0,
            ..Default::default()
        })
        .await?)
}

/// Recibe eventos hasta el siguiente `AuditProgress`.
async fn next_progress(
    rx: &mut tokio::sync::broadcast::Receiver<AppEvent>,
) -> Result<(Uuid, usize, usize, usize), Box<dyn std::error::Error>> {
    loop {
        if let AppEvent::AuditProgress {
            run_id,
            processed,
            total,
            issues_found,
        } = rx.recv().await?
        {
            return Ok((run_id, processed, total, issues_found));
        }
    }
}

#[tokio::test]
async fn run_deep_pausa_y_reanuda_desde_el_cursor() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let seeded = seed(&dir).await?;
    let db = seeded.db;

    // Run en background con lotes de 1 fichero: al recibir el primer evento de
    // progreso se cancela el token → el run debe pausar con cursor parcial.
    let (audit_bg, bus) = build_audit(&db);
    let mut rx = bus.subscribe();
    let token = CancellationToken::new();
    let token_bg = token.clone();
    let root_bg = seeded.root.clone();
    let handle =
        tokio::spawn(async move { audit_bg.run_deep(Some(&root_bg), None, token_bg, 1).await });

    let (run_id, processed, total, _) = next_progress(&mut rx).await?;
    assert_eq!(processed, 1);
    assert_eq!(total, 5);
    token.cancel();
    let paused = handle.await??;

    assert_eq!(run_id, paused.id);
    assert!(
        paused.finished_at.is_some(),
        "run pausado debe cerrar finished_at"
    );
    assert!(
        paused.cursor_json.is_some(),
        "run pausado debe persistir cursor"
    );
    assert!(paused.files_read >= 1 && paused.files_read < 5);

    // El run persistido coincide (la BD trunca las fechas a ms) y el cursor es
    // reanudable.
    let persisted = db.get_audit_run(paused.id).await?;
    assert_eq!(persisted.mode, paused.mode);
    assert_eq!(persisted.files_read, paused.files_read);
    assert_eq!(persisted.issues_found, paused.issues_found);
    assert_eq!(persisted.errors_json, paused.errors_json);
    assert_eq!(persisted.cursor_json, paused.cursor_json);
    assert!(persisted.finished_at.is_some());
    assert_eq!(db.latest_deep_cursor().await?, paused.cursor_json);

    // Reanudación: cursor None → lee latest_deep_cursor y continúa la cadena.
    let (audit_resume, bus_resume) = build_audit(&db);
    let mut rx_resume = bus_resume.subscribe();
    let resumed = audit_resume
        .run_deep(Some(&seeded.root), None, CancellationToken::new(), 10)
        .await?;

    assert_eq!(resumed.files_read, 5 - paused.files_read);
    assert_eq!(resumed.cursor_json, None, "run completado limpia el cursor");
    assert!(resumed.finished_at.is_some());
    // Progreso acumulativo de la cadena en el evento final.
    let (resumed_id, processed2, total2, _) = next_progress(&mut rx_resume).await?;
    assert_eq!(resumed_id, resumed.id);
    assert_eq!(processed2, 5);
    assert_eq!(total2, 5);

    // Errores acumulativos de la cadena: el fichero ausente está coleccionado.
    assert!(resumed.errors_json.contains("05 - Fantasma.flac"));

    // Incidencias sin duplicar (dedup por huella): R09 en pistas 2 y 3, R07 en 4.
    assert_eq!(paused.issues_found + resumed.issues_found, 3);
    let open = open_issues(&db).await?;
    assert_eq!(open.len(), 3);
    assert_eq!(open.iter().filter(|i| i.rule_id == "R09").count(), 2);
    assert_eq!(open.iter().filter(|i| i.rule_id == "R07").count(), 1);
    Ok(())
}

#[tokio::test]
async fn run_deep_precancelado_pausa_sin_procesar() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let seeded = seed(&dir).await?;
    let (audit, _bus) = build_audit(&seeded.db);

    let token = CancellationToken::new();
    token.cancel();
    let run = audit.run_deep(Some(&seeded.root), None, token, 10).await?;

    assert_eq!(run.files_read, 0);
    assert_eq!(run.issues_found, 0);
    assert!(run.finished_at.is_some());
    // Sin pistas procesadas no hay nada que reanudar → sin cursor.
    assert_eq!(run.cursor_json, None);
    assert_eq!(seeded.db.latest_deep_cursor().await?, None);
    assert_eq!(open_issues(&seeded.db).await?, [] as [TagIssue; 0]);
    Ok(())
}

#[tokio::test]
async fn run_deep_segundo_paso_deduplica_por_huella() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let seeded = seed(&dir).await?;
    let (audit, _bus) = build_audit(&seeded.db);

    let first = audit
        .run_deep(Some(&seeded.root), None, CancellationToken::new(), 2)
        .await?;
    assert_eq!(first.issues_found, 3);
    assert_eq!(first.cursor_json, None);
    assert_eq!(open_issues(&seeded.db).await?.len(), 3);

    // Segundo paso completo sin cambios: ninguna incidencia nueva.
    let second = audit
        .run_deep(Some(&seeded.root), None, CancellationToken::new(), 2)
        .await?;
    assert_eq!(second.issues_found, 0);
    assert_eq!(open_issues(&seeded.db).await?.len(), 3);
    Ok(())
}

#[tokio::test]
async fn run_deep_resuelve_stale_al_limpiar_el_fichero() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let seeded = seed(&dir).await?;
    let (audit, _bus) = build_audit(&seeded.db);

    audit
        .run_deep(Some(&seeded.root), None, CancellationToken::new(), 2)
        .await?;
    assert_eq!(open_issues(&seeded.db).await?.len(), 3);

    // Limpia el GENRE con mojibake del fichero 2 y re-audita.
    let store = LoftyMetadataStore;
    let mut clean = BTreeMap::new();
    clean.insert("GENRE".to_string(), "Música".to_string());
    store.apply_tag_patch(&seeded.files[1], &clean, &[] as &[String])?;

    let run = audit
        .run_deep(Some(&seeded.root), None, CancellationToken::new(), 2)
        .await?;
    assert_eq!(run.issues_found, 0);

    // La incidencia R09 de la pista 2 queda resuelta; las demás siguen abiertas.
    let open = open_issues(&seeded.db).await?;
    assert_eq!(open.len(), 2);
    assert!(open.iter().any(|i| i.rule_id == "R07"));
    assert_eq!(open.iter().filter(|i| i.rule_id == "R09").count(), 1);
    let resolved = seeded
        .db
        .list_issues(&AuditIssueFilter {
            status: Some(IssueStatus::Resolved),
            limit: 100,
            offset: 0,
            ..Default::default()
        })
        .await?;
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].rule_id, "R09");
    assert_eq!(resolved[0].entity_id, Uuid::from_u128(2));
    Ok(())
}

#[tokio::test]
async fn r09_propone_y_previsualiza_valor_limpio() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let seeded = seed(&dir).await?;
    let (audit, _bus) = build_audit(&seeded.db);

    audit
        .run_deep(Some(&seeded.root), None, CancellationToken::new(), 10)
        .await?;

    // Incidencia R09 de la pista 2 (GENRE con mojibake) → propose → preview.
    let r09 = open_issues(&seeded.db)
        .await?
        .into_iter()
        .find(|i| i.rule_id == "R09" && i.entity_id == Uuid::from_u128(2))
        .ok_or("se esperaba R09 en la pista 2")?;

    let proposal_id = audit.propose_fix(&[r09.id]).await?;
    let preview = audit.preview_fix(proposal_id).await?;
    assert_eq!(preview.file_count, 1);
    assert_eq!(preview.items.len(), 1);
    let change = preview.items[0]
        .changes
        .iter()
        .find(|c| c.field == "GENRE")
        .ok_or("se esperaba cambio en GENRE")?;
    assert_eq!(change.before.as_deref(), Some("M\u{c3}\u{ba}sica"));
    assert_eq!(change.after.as_deref(), Some("Música"));
    Ok(())
}

#[tokio::test]
async fn r07_y_r10_solo_informan_sin_parches() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let seeded = seed(&dir).await?;
    let db = &seeded.db;
    let (audit, _bus) = build_audit(db);

    // R07: duración desviada de la pista 4 (audit profundo).
    audit
        .run_deep(Some(&seeded.root), None, CancellationToken::new(), 10)
        .await?;
    let r07 = open_issues(db)
        .await?
        .into_iter()
        .find(|i| i.rule_id == "R07")
        .ok_or("se esperaba R07")?;

    // R10: segundo álbum con variante de case/espacios de la misma clave
    // (instantáneo; `normalized_key` distinto para no activar R06).
    let mut dup = album(&format!("{}/dup", seeded.root));
    dup.id = Uuid::from_u128(901);
    dup.album_artist = " test artist ".to_string();
    dup.title = "Deep  Album".to_string();
    dup.normalized_key = "otra::clave".to_string();
    db.upsert_album(&dup, &[] as &[Track], &[] as &[Tag])
        .await?;
    audit.run_instant().await?;
    let r10: Vec<TagIssue> = open_issues(db)
        .await?
        .into_iter()
        .filter(|i| i.rule_id == "R10")
        .collect();
    assert_eq!(r10.len(), 2);

    // propose_fix sobre R07 + R10: sin parches (solo informan; la decisión de
    // fusión de duplicados y la duración etiquetada no son corrección mecánica).
    let mut ids: Vec<Uuid> = r10.iter().map(|i| i.id).collect();
    ids.push(r07.id);
    let proposal_id = audit.propose_fix(&ids).await?;
    let (_, patches_json) = db.load_proposal(proposal_id).await?;
    let patches: Vec<(PathBuf, BTreeMap<String, String>)> = serde_json::from_str(&patches_json)?;
    assert_eq!(patches, [] as [(PathBuf, BTreeMap<String, String>); 0]);

    // Preview de la propuesta vacía → InvalidInput.
    let err = audit
        .preview_fix(proposal_id)
        .await
        .err()
        .ok_or("preview_fix debía fallar con la propuesta vacía")?;
    assert!(matches!(err, soulcrate_core::CoreError::InvalidInput(_)));
    Ok(())
}
