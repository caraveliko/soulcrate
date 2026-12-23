//! Integración del audit instantáneo (spec 2026-12-23, lote B):
//! detección de incidencias, dedup por huella en el segundo run y
//! resolución de stale al corregir los datos. Sin I/O de ficheros.

use chrono::Utc;
use pretty_assertions::assert_eq;
use soulcrate_core::{
    Album, AuditIssueFilter, EventBus, IssueStatus, LibraryRepository, MetadataStore, Tag,
    TagIssue, Track, normalize_key, ports::AuditRepository,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LoftyMetadataStore, MutationManager, TagAudit, TagEditorService};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

/// `TagAudit` con editor real (lote E: el constructor recibe también el
/// `MetadataStore` y el `EventBus`); este test solo ejercita `run_instant`
/// (solo SQL).
fn build_audit(db: &SqliteDb) -> TagAudit {
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let backup_dir = std::env::temp_dir().join(format!("soulcrate-audit-test-{}", Uuid::new_v4()));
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

fn defect_album() -> Album {
    let now = Utc::now();
    Album {
        id: Uuid::from_u128(100),
        album_artist: "Portishead".to_string(),
        title: "Dummy".to_string(),
        normalized_key: normalize_key("Portishead", "Dummy"),
        year: None,         // → R02
        release_date: None, // → R02
        format: "FLAC".to_string(),
        is_lossless: true,
        total_discs: 1,
        total_tracks: 3,
        total_duration_ms: 720_000,
        root_path: "/music/Portishead/Dummy [FLAC]".to_string(),
        cover_path: None, // → R03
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

fn defect_track(album_id: Uuid, id: Uuid, num: i32, title: &str, artist: &str) -> Track {
    let now = Utc::now();
    Track {
        id,
        album_id,
        disc_number: 1,
        track_number: num,
        title: title.to_string(),
        artist: artist.to_string(),
        duration_ms: 240_000,
        file_path: format!("/music/Portishead/Dummy [FLAC]/{num:02} - {title}.flac"),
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

async fn issues_with_status(
    db: &SqliteDb,
    status: IssueStatus,
) -> Result<Vec<TagIssue>, Box<dyn std::error::Error>> {
    Ok(db
        .list_issues(&AuditIssueFilter {
            status: Some(status),
            limit: 100,
            offset: 0,
            ..Default::default()
        })
        .await?)
}

#[tokio::test]
async fn run_instant_detects_dedupes_and_resolves() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let album = defect_album();
    let album_id = album.id;
    // Defectos: t1 title placeholder (R01); t2 número duplicado (R04) y
    // espacio final (R08); t3 artista distinto (R05) y hueco 1,1,3 (R04);
    // álbum sin año (R02) ni carátula (R03).
    let tracks = vec![
        defect_track(album_id, Uuid::from_u128(1), 1, "Track 01", "Portishead"),
        defect_track(album_id, Uuid::from_u128(2), 1, "Sour Times ", "Portishead"),
        defect_track(album_id, Uuid::from_u128(3), 3, "Glory Box", "Otro Artista"),
    ];
    db.upsert_album(&album, &tracks, &[] as &[Tag]).await?;

    let audit = build_audit(&db);

    // 1) Primer run: encuentra las incidencias esperadas.
    let run = audit.run_instant().await?;
    assert_eq!(run.issues_found, 6);
    let open = issues_with_status(&db, IssueStatus::Open).await?;
    assert_eq!(open.len(), 6);
    let rules: BTreeSet<&str> = open.iter().map(|i| i.rule_id.as_str()).collect();
    for expected in ["R01", "R02", "R03", "R04", "R05", "R08"] {
        assert!(
            rules.contains(expected),
            "falta la regla {expected} en {rules:?}"
        );
    }

    // 2) Segundo run sin cambios: dedup por huella, ninguna incidencia nueva.
    let run2 = audit.run_instant().await?;
    assert_eq!(run2.issues_found, 0);
    let open2 = issues_with_status(&db, IssueStatus::Open).await?;
    assert_eq!(open2.len(), open.len());

    // 3) Corrección de los datos (mismos ids) + tercer run: las incidencias
    //    cuyas huellas ya no aparecen quedan resolved.
    let mut fixed_album = album.clone();
    fixed_album.year = Some(1994);
    fixed_album.release_date = Some("1994-08-22".to_string());
    fixed_album.cover_path = Some("/music/Portishead/Dummy [FLAC]/cover.jpg".to_string());
    fixed_album.updated_at = Utc::now();
    let fixed_tracks = vec![
        defect_track(album_id, Uuid::from_u128(1), 1, "Mysterons", "Portishead"),
        defect_track(album_id, Uuid::from_u128(2), 2, "Sour Times", "Portishead"),
        defect_track(album_id, Uuid::from_u128(3), 3, "Glory Box", "Portishead"),
    ];
    db.upsert_album(&fixed_album, &fixed_tracks, &[] as &[Tag])
        .await?;

    let run3 = audit.run_instant().await?;
    assert_eq!(run3.issues_found, 0);
    assert_eq!(
        issues_with_status(&db, IssueStatus::Open).await?,
        [] as [TagIssue; 0]
    );
    let resolved = issues_with_status(&db, IssueStatus::Resolved).await?;
    assert_eq!(resolved.len(), 6);
    assert!(resolved.iter().all(|i| i.resolved_at.is_some()));
    Ok(())
}
