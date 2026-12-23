use chrono::{DateTime, Utc};
use soulcrate_core::ports::AuditRepository;
use soulcrate_core::{
    AuditIssueFilter, AuditMode, AuditRun, AuditSeverity, EntityKind, IssueStatus, TagIssue,
};
use soulcrate_db::SqliteDb;
use uuid::Uuid;

fn ts(raw: &str) -> Result<DateTime<Utc>, Box<dyn std::error::Error>> {
    Ok(DateTime::parse_from_rfc3339(raw)?.with_timezone(&Utc))
}

fn sample_issue(
    rule_id: &str,
    severity: AuditSeverity,
    entity_kind: EntityKind,
    entity_id: Uuid,
    fingerprint: &str,
) -> TagIssue {
    TagIssue {
        id: Uuid::new_v4(),
        fingerprint: fingerprint.to_string(),
        rule_id: rule_id.to_string(),
        severity,
        entity_kind,
        entity_id,
        evidence_json: r#"{"observed":"x"}"#.to_string(),
        status: IssueStatus::Open,
        ignore_reason: None,
        detected_at: Utc::now(),
        resolved_at: None,
    }
}

/// Sembrado mínimo por SQL (columnas NOT NULL del schema 0001).
async fn seed_album_with_track(
    db: &SqliteDb,
    root: &str,
) -> Result<(Uuid, Uuid), Box<dyn std::error::Error>> {
    let album_id = Uuid::new_v4();
    let track_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO albums (id, album_artist, title, normalized_key, format, is_lossless, root_path) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .bind(album_id.to_string())
    .bind("Portishead")
    .bind("Dummy")
    .bind("portishead::dummy")
    .bind("FLAC")
    .bind(1)
    .bind(root)
    .execute(db.pool())
    .await?;
    sqlx::query(
        "INSERT INTO tracks (id, album_id, title, artist, duration_ms, file_path, \
         file_size_bytes, file_mtime_unix, xxh3_hash, codec, is_lossless, sample_rate_hz) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )
    .bind(track_id.to_string())
    .bind(album_id.to_string())
    .bind("Mysterons")
    .bind("Portishead")
    .bind(240_000i64)
    .bind(format!("{root}/01 - Mysterons.flac"))
    .bind(25_000_000i64)
    .bind(1_700_000_000i64)
    .bind("hash-audit-1")
    .bind("flac")
    .bind(1)
    .bind(44_100i64)
    .execute(db.pool())
    .await?;
    Ok((album_id, track_id))
}

#[tokio::test]
async fn upsert_issue_dedupes_by_fingerprint() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let entity_id = Uuid::new_v4();
    let issue = sample_issue(
        "R01",
        AuditSeverity::Critical,
        EntityKind::Track,
        entity_id,
        "fp-dedup",
    );
    assert!(db.upsert_issue(&issue).await?);

    // Misma huella, distinto id → no es nueva y no duplica fila.
    let repeat = sample_issue(
        "R01",
        AuditSeverity::Critical,
        EntityKind::Track,
        entity_id,
        "fp-dedup",
    );
    assert!(!db.upsert_issue(&repeat).await?);

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tag_issues")
        .fetch_one(db.pool())
        .await?;
    assert_eq!(count, 1);
    Ok(())
}

#[tokio::test]
async fn upsert_reopens_resolved() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let entity_id = Uuid::new_v4();
    let issue = sample_issue(
        "R03",
        AuditSeverity::Warning,
        EntityKind::Album,
        entity_id,
        "fp-reopen",
    );
    assert!(db.upsert_issue(&issue).await?);
    db.resolve_issues(&[issue.id]).await?;

    let reopened = sample_issue(
        "R03",
        AuditSeverity::Warning,
        EntityKind::Album,
        entity_id,
        "fp-reopen",
    );
    assert!(!db.upsert_issue(&reopened).await?);

    let open = db
        .list_issues(&AuditIssueFilter {
            status: Some(IssueStatus::Open),
            limit: 10,
            offset: 0,
            ..Default::default()
        })
        .await?;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].fingerprint, "fp-reopen");
    assert_eq!(open[0].status, IssueStatus::Open);
    assert!(open[0].resolved_at.is_none());
    Ok(())
}

#[tokio::test]
async fn resolve_stale_diff() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let a = sample_issue(
        "R08",
        AuditSeverity::Info,
        EntityKind::Track,
        Uuid::new_v4(),
        "fp-a",
    );
    let b = sample_issue(
        "R08",
        AuditSeverity::Info,
        EntityKind::Track,
        Uuid::new_v4(),
        "fp-b",
    );
    db.upsert_issue(&a).await?;
    db.upsert_issue(&b).await?;

    let open = db.open_fingerprints("R08").await?;
    assert_eq!(open.len(), 2);

    // Simulación de stale-resolution: solo "fp-a" sigue viva en el último run.
    let stale: Vec<Uuid> = open
        .iter()
        .filter(|(_, fp)| fp != "fp-a")
        .map(|(id, _)| *id)
        .collect();
    db.resolve_issues(&stale).await?;

    let still_open = db.open_fingerprints("R08").await?;
    assert_eq!(still_open.len(), 1);
    assert_eq!(still_open[0].1, "fp-a");
    Ok(())
}

#[tokio::test]
async fn list_issues_filters() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let (album_id, track_id) = seed_album_with_track(&db, "/music/audit").await?;
    let other_album = Uuid::new_v4();

    db.upsert_issue(&sample_issue(
        "R01",
        AuditSeverity::Critical,
        EntityKind::Track,
        track_id,
        "fp-crit",
    ))
    .await?;
    db.upsert_issue(&sample_issue(
        "R02",
        AuditSeverity::Warning,
        EntityKind::Album,
        album_id,
        "fp-warn",
    ))
    .await?;
    db.upsert_issue(&sample_issue(
        "R03",
        AuditSeverity::Info,
        EntityKind::Album,
        other_album,
        "fp-info",
    ))
    .await?;

    let all = db
        .list_issues(&AuditIssueFilter {
            limit: 50,
            offset: 0,
            ..Default::default()
        })
        .await?;
    assert_eq!(all.len(), 3);
    // Orden por severidad: critical, warning, info.
    let rules: Vec<&str> = all.iter().map(|i| i.rule_id.as_str()).collect();
    assert_eq!(rules, vec!["R01", "R02", "R03"]);

    let criticals = db
        .list_issues(&AuditIssueFilter {
            severity: Some(AuditSeverity::Critical),
            limit: 50,
            offset: 0,
            ..Default::default()
        })
        .await?;
    assert_eq!(criticals.len(), 1);
    assert_eq!(criticals[0].rule_id, "R01");

    // album_id filtra la issue del álbum Y las de sus tracks (vía join).
    let by_album = db
        .list_issues(&AuditIssueFilter {
            album_id: Some(album_id),
            limit: 50,
            offset: 0,
            ..Default::default()
        })
        .await?;
    let by_album_rules: Vec<&str> = by_album.iter().map(|i| i.rule_id.as_str()).collect();
    assert_eq!(by_album_rules, vec!["R01", "R02"]);

    // Paginación.
    let page = db
        .list_issues(&AuditIssueFilter {
            limit: 1,
            offset: 1,
            ..Default::default()
        })
        .await?;
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].rule_id, "R02");
    Ok(())
}

#[tokio::test]
async fn set_issue_status_ignore_and_reopen() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let issue = sample_issue(
        "R05",
        AuditSeverity::Warning,
        EntityKind::Track,
        Uuid::new_v4(),
        "fp-status",
    );
    db.upsert_issue(&issue).await?;

    db.set_issue_status(issue.id, IssueStatus::Ignored, Some("compilación real"))
        .await?;
    let ignored = db.get_issues(&[issue.id]).await?;
    assert_eq!(ignored.len(), 1);
    assert_eq!(ignored[0].status, IssueStatus::Ignored);
    assert_eq!(
        ignored[0].ignore_reason.as_deref(),
        Some("compilación real")
    );

    db.set_issue_status(issue.id, IssueStatus::Open, None)
        .await?;
    let open = db.get_issues(&[issue.id]).await?;
    assert_eq!(open[0].status, IssueStatus::Open);
    assert_eq!(open[0].ignore_reason, None);
    assert!(open[0].resolved_at.is_none());
    Ok(())
}

#[tokio::test]
async fn proposal_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let id = Uuid::new_v4();
    let issues = [Uuid::new_v4(), Uuid::new_v4()];
    let patches = r#"[["/music/a/01 - Song.flac",{"title":"Song"}]]"#;

    db.save_proposal(id, &issues, patches).await?;
    let (loaded_ids, loaded_patches) = db.load_proposal(id).await?;
    assert_eq!(loaded_ids, issues);
    assert_eq!(loaded_patches, patches);
    Ok(())
}

#[tokio::test]
async fn audit_run_roundtrip_and_latest_deep_cursor() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let older = AuditRun {
        id: Uuid::new_v4(),
        mode: AuditMode::Deep,
        started_at: ts("2026-12-23T20:00:00.000Z")?,
        finished_at: None,
        cursor_json: Some("/music/older.flac".to_string()),
        files_read: 10,
        errors_json: r#"["nas timeout"]"#.to_string(),
        issues_found: 2,
    };
    let newer = AuditRun {
        id: Uuid::new_v4(),
        mode: AuditMode::Deep,
        started_at: ts("2026-12-23T21:00:00.000Z")?,
        finished_at: Some(ts("2026-12-23T21:30:00.500Z")?),
        cursor_json: Some("/music/newer.flac".to_string()),
        files_read: 20,
        errors_json: "[]".to_string(),
        issues_found: 5,
    };
    let instant = AuditRun {
        id: Uuid::new_v4(),
        mode: AuditMode::Instant,
        started_at: ts("2026-12-23T22:00:00.000Z")?,
        finished_at: None,
        cursor_json: None,
        files_read: 0,
        errors_json: "[]".to_string(),
        issues_found: 0,
    };

    db.create_audit_run(&older).await?;
    db.create_audit_run(&newer).await?;
    db.create_audit_run(&instant).await?;

    let loaded = db.get_audit_run(newer.id).await?;
    assert_eq!(loaded, newer);

    // El cursor más reciente es del run deep "newer" (el instant no cuenta).
    assert_eq!(
        db.latest_deep_cursor().await?,
        Some("/music/newer.flac".to_string())
    );

    // Update típico de fin de run.
    let mut finished = instant.clone();
    finished.finished_at = Some(ts("2026-12-23T22:00:01.250Z")?);
    finished.files_read = 7;
    finished.issues_found = 1;
    db.update_audit_run(&finished).await?;
    let reloaded = db.get_audit_run(instant.id).await?;
    assert_eq!(reloaded, finished);

    // Run inexistente → NotFound.
    assert!(db.get_audit_run(Uuid::new_v4()).await.is_err());
    Ok(())
}

#[tokio::test]
async fn audit_rows_project_library_tables() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let (album_id, track_id) = seed_album_with_track(&db, "/music/audit-rows").await?;

    let tracks = db.audit_track_rows().await?;
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].id, track_id);
    assert_eq!(tracks[0].album_id, album_id);
    assert_eq!(tracks[0].title, "Mysterons");
    assert_eq!(tracks[0].artist, "Portishead");
    assert_eq!(tracks[0].duration_ms, 240_000);
    assert_eq!(tracks[0].file_path, "/music/audit-rows/01 - Mysterons.flac");
    assert_eq!(tracks[0].file_size_bytes, 25_000_000);
    assert_eq!(tracks[0].file_mtime_unix, 1_700_000_000);
    assert_eq!(tracks[0].disc_number, 1);
    assert_eq!(tracks[0].track_number, 1);

    let albums = db.audit_album_rows().await?;
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].id, album_id);
    assert_eq!(albums[0].album_artist, "Portishead");
    assert_eq!(albums[0].title, "Dummy");
    assert_eq!(albums[0].normalized_key, "portishead::dummy");
    assert_eq!(albums[0].year, None);
    assert_eq!(albums[0].release_date, None);
    assert_eq!(albums[0].cover_path, None);
    assert_eq!(albums[0].root_path, "/music/audit-rows");
    Ok(())
}

/// Siembra un álbum (root único) con una pista de ids deterministas para
/// probar la paginación por cursor (`id` TEXT ordenable lexicográficamente).
async fn seed_page_track(
    db: &SqliteDb,
    album_u128: u128,
    track_u128: u128,
    album_root: &str,
) -> Result<(Uuid, Uuid), Box<dyn std::error::Error>> {
    let album_id = Uuid::from_u128(album_u128);
    let track_id = Uuid::from_u128(track_u128);
    sqlx::query(
        "INSERT INTO albums (id, album_artist, title, normalized_key, format, is_lossless, root_path) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .bind(album_id.to_string())
    .bind("Portishead")
    .bind(format!("Dummy {album_u128}"))
    .bind(format!("portishead::dummy-{album_u128}"))
    .bind("FLAC")
    .bind(1)
    .bind(album_root)
    .execute(db.pool())
    .await?;
    sqlx::query(
        "INSERT INTO tracks (id, album_id, title, artist, duration_ms, file_path, \
         file_size_bytes, file_mtime_unix, xxh3_hash, codec, is_lossless, sample_rate_hz) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )
    .bind(track_id.to_string())
    .bind(album_id.to_string())
    .bind("Mysterons")
    .bind("Portishead")
    .bind(240_000i64)
    .bind(format!("{album_root}/01 - Mysterons.flac"))
    .bind(25_000_000i64)
    .bind(1_700_000_000i64)
    .bind(format!("hash-page-{track_u128}"))
    .bind("flac")
    .bind(1)
    .bind(44_100i64)
    .execute(db.pool())
    .await?;
    Ok((album_id, track_id))
}

#[tokio::test]
async fn audit_track_rows_page_cursor_and_root_filter() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let (_, t1) = seed_page_track(&db, 0x101, 0x10, "/music/page/album-1").await?;
    let (_, t2) = seed_page_track(&db, 0x102, 0x20, "/music/page/album-2").await?;
    let (_, t3) = seed_page_track(&db, 0x103, 0x30, "/music/page/album-2/cd1").await?;
    let (_, t4) = seed_page_track(&db, 0x104, 0x40, "/music/other/album-1").await?;

    // Sin filtro de raíz: todas, ordenadas por id (orden lexicográfico estable).
    let all = db.audit_track_rows_page(None, None, 10).await?;
    let ids: Vec<Uuid> = all.iter().map(|t| t.id).collect();
    let mut sorted = ids.clone();
    sorted.sort_by_key(Uuid::to_string);
    assert_eq!(ids, sorted);
    assert_eq!(ids.len(), 4);

    // Filtro por raíz: la propia ruta y sus descendientes.
    let under_page = db
        .audit_track_rows_page(Some("/music/page"), None, 10)
        .await?;
    let page_ids: Vec<Uuid> = under_page.iter().map(|t| t.id).collect();
    assert!(page_ids.contains(&t1) && page_ids.contains(&t2) && page_ids.contains(&t3));
    assert!(!page_ids.contains(&t4));

    // Cursor `after_id` + límite: recorrido página a página sin solapes.
    let first = db.audit_track_rows_page(None, None, 1).await?;
    assert_eq!(first.len(), 1);
    let second = db.audit_track_rows_page(None, Some(first[0].id), 1).await?;
    assert_eq!(second.len(), 1);
    assert_ne!(second[0].id, first[0].id);
    let rest = db
        .audit_track_rows_page(None, Some(second[0].id), 10)
        .await?;
    assert_eq!(rest.len(), 2);
    let exhausted = db.audit_track_rows_page(None, Some(rest[1].id), 10).await?;
    assert_eq!(exhausted, [] as [soulcrate_core::AuditTrackRow; 0]);

    // El cursor combinado con la raíz también respeta el filtro.
    let page_after_t1 = db
        .audit_track_rows_page(Some("/music/page"), Some(t1), 10)
        .await?;
    let after_ids: Vec<Uuid> = page_after_t1.iter().map(|t| t.id).collect();
    assert!(after_ids.contains(&t2) && after_ids.contains(&t3));
    assert!(!after_ids.contains(&t4));

    // Recuento total y por raíz (denominador de AuditProgress).
    assert_eq!(db.count_audit_track_rows(None).await?, 4);
    assert_eq!(db.count_audit_track_rows(Some("/music/page")).await?, 3);
    assert_eq!(db.count_audit_track_rows(Some("/music/other")).await?, 1);
    assert_eq!(db.count_audit_track_rows(Some("/music/missing")).await?, 0);
    Ok(())
}
