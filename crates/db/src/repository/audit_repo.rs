use crate::pool::SqliteDb;
use async_trait::async_trait;
use chrono::Utc;
use soulcrate_core::{
    AuditAlbumRow, AuditIssueFilter, AuditMode, AuditRepository, AuditRun, AuditSeverity,
    AuditTrackRow, CoreError, CoreResult, EntityKind, IssueStatus, TagIssue,
};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use super::helpers::{
    SqlBind, bind_all, db_err, descendant_like_pattern, fmt_dt, parse_dt, parse_opt_dt, parse_uuid,
    push_text,
};

const ISSUE_COLS: &str = "id, fingerprint, rule_id, severity, entity_kind, entity_id, \
     evidence_json, status, ignore_reason, detected_at, resolved_at";
const RUN_COLS: &str = "id, mode, started_at, finished_at, cursor_json, files_read, \
     errors_json, issues_found";
const AUDIT_TRACK_COLS: &str = "t.id, t.album_id, t.disc_number, t.track_number, t.title, \
     t.artist, t.duration_ms, t.file_path, t.file_size_bytes, t.file_mtime_unix";
const AUDIT_TRACK_FROM: &str = "FROM tracks t JOIN albums a ON a.id = t.album_id";

fn parse_severity(raw: &str) -> CoreResult<AuditSeverity> {
    match raw {
        "critical" => Ok(AuditSeverity::Critical),
        "warning" => Ok(AuditSeverity::Warning),
        "info" => Ok(AuditSeverity::Info),
        other => Err(CoreError::Database(format!(
            "invalid issue severity: {other}"
        ))),
    }
}

fn parse_issue_status(raw: &str) -> CoreResult<IssueStatus> {
    match raw {
        "open" => Ok(IssueStatus::Open),
        "ignored" => Ok(IssueStatus::Ignored),
        "resolved" => Ok(IssueStatus::Resolved),
        other => Err(CoreError::Database(format!(
            "invalid issue status: {other}"
        ))),
    }
}

fn parse_entity_kind(raw: &str) -> CoreResult<EntityKind> {
    match raw {
        "track" => Ok(EntityKind::Track),
        "album" => Ok(EntityKind::Album),
        other => Err(CoreError::Database(format!("invalid entity kind: {other}"))),
    }
}

fn parse_audit_mode(raw: &str) -> CoreResult<AuditMode> {
    match raw {
        "instant" => Ok(AuditMode::Instant),
        "deep" => Ok(AuditMode::Deep),
        other => Err(CoreError::Database(format!("invalid audit mode: {other}"))),
    }
}

fn row_to_issue(row: &SqliteRow) -> CoreResult<TagIssue> {
    let id: String = row.try_get("id").map_err(db_err)?;
    let entity_id: String = row.try_get("entity_id").map_err(db_err)?;
    let severity: String = row.try_get("severity").map_err(db_err)?;
    let entity_kind: String = row.try_get("entity_kind").map_err(db_err)?;
    let status: String = row.try_get("status").map_err(db_err)?;
    let detected_at: String = row.try_get("detected_at").map_err(db_err)?;
    let resolved_at: Option<String> = row.try_get("resolved_at").map_err(db_err)?;
    Ok(TagIssue {
        id: parse_uuid(&id)?,
        fingerprint: row.try_get("fingerprint").map_err(db_err)?,
        rule_id: row.try_get("rule_id").map_err(db_err)?,
        severity: parse_severity(&severity)?,
        entity_kind: parse_entity_kind(&entity_kind)?,
        entity_id: parse_uuid(&entity_id)?,
        evidence_json: row.try_get("evidence_json").map_err(db_err)?,
        status: parse_issue_status(&status)?,
        ignore_reason: row.try_get("ignore_reason").map_err(db_err)?,
        detected_at: parse_dt(&detected_at)?,
        resolved_at: parse_opt_dt(resolved_at)?,
    })
}

fn row_to_run(row: &SqliteRow) -> CoreResult<AuditRun> {
    let id: String = row.try_get("id").map_err(db_err)?;
    let mode: String = row.try_get("mode").map_err(db_err)?;
    let started_at: String = row.try_get("started_at").map_err(db_err)?;
    let finished_at: Option<String> = row.try_get("finished_at").map_err(db_err)?;
    Ok(AuditRun {
        id: parse_uuid(&id)?,
        mode: parse_audit_mode(&mode)?,
        started_at: parse_dt(&started_at)?,
        finished_at: parse_opt_dt(finished_at)?,
        cursor_json: row.try_get("cursor_json").map_err(db_err)?,
        files_read: row.try_get("files_read").map_err(db_err)?,
        errors_json: row.try_get("errors_json").map_err(db_err)?,
        issues_found: row.try_get("issues_found").map_err(db_err)?,
    })
}

fn row_to_audit_track(row: &SqliteRow) -> CoreResult<AuditTrackRow> {
    let id: String = row.try_get("id").map_err(db_err)?;
    let album_id: String = row.try_get("album_id").map_err(db_err)?;
    Ok(AuditTrackRow {
        id: parse_uuid(&id)?,
        album_id: parse_uuid(&album_id)?,
        disc_number: row.try_get("disc_number").map_err(db_err)?,
        track_number: row.try_get("track_number").map_err(db_err)?,
        title: row.try_get("title").map_err(db_err)?,
        artist: row.try_get("artist").map_err(db_err)?,
        duration_ms: row.try_get("duration_ms").map_err(db_err)?,
        file_path: row.try_get("file_path").map_err(db_err)?,
        file_size_bytes: row.try_get("file_size_bytes").map_err(db_err)?,
        file_mtime_unix: row.try_get("file_mtime_unix").map_err(db_err)?,
    })
}

/// Cláusula de raíz (igualdad + descendientes) con sus dos binds, siguiendo el
/// orden de placeholders de `push_text`.
fn push_root_clause(clauses: &mut Vec<String>, binds: &mut Vec<SqlBind>, root: &str) {
    binds.push(SqlBind::Text(root.to_string()));
    let eq = format!("?{}", binds.len());
    binds.push(SqlBind::Text(descendant_like_pattern(root)));
    let like = format!("?{}", binds.len());
    clauses.push(format!(
        "(a.root_path = {eq} OR a.root_path LIKE {like} ESCAPE '\\')"
    ));
}

/// `WHERE` compuesto por AND, o cadena vacía si no hay cláusulas.
fn join_where(clauses: &[String]) -> String {
    if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    }
}

#[async_trait]
impl AuditRepository for SqliteDb {
    async fn audit_track_rows(&self) -> CoreResult<Vec<AuditTrackRow>> {
        let sql = format!("SELECT {AUDIT_TRACK_COLS} {AUDIT_TRACK_FROM} ORDER BY t.file_path");
        let rows = sqlx::query(&sql)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?;
        rows.iter().map(row_to_audit_track).collect()
    }

    async fn audit_track_rows_page(
        &self,
        root_path: Option<&str>,
        after_id: Option<Uuid>,
        limit: u32,
    ) -> CoreResult<Vec<AuditTrackRow>> {
        // WHERE dinámico con el idiom clauses/binds de `list_issues`; el filtro
        // de raíz usa dos binds (igualdad + patrón de descendientes, mismo
        // criterio que `list_tracks_under_root`). El cursor va por `t.id`
        // (UUID v4 TEXT: orden lexicográfico estable).
        let mut clauses: Vec<String> = Vec::new();
        let mut binds: Vec<SqlBind> = Vec::new();
        if let Some(root) = root_path {
            push_root_clause(&mut clauses, &mut binds, root);
        }
        if let Some(after) = after_id {
            push_text(&mut clauses, &mut binds, &after.to_string(), |ph| {
                format!("t.id > {ph}")
            });
        }
        let where_sql = join_where(&clauses);
        binds.push(SqlBind::Int(i64::from(limit)));
        let limit_ph = format!("?{}", binds.len());
        let sql = format!(
            "SELECT {AUDIT_TRACK_COLS} {AUDIT_TRACK_FROM} {where_sql} \
             ORDER BY t.id LIMIT {limit_ph}"
        );
        let rows = bind_all(sqlx::query(&sql), &binds)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?;
        rows.iter().map(row_to_audit_track).collect()
    }

    async fn count_audit_track_rows(&self, root_path: Option<&str>) -> CoreResult<i64> {
        let mut clauses: Vec<String> = Vec::new();
        let mut binds: Vec<SqlBind> = Vec::new();
        if let Some(root) = root_path {
            push_root_clause(&mut clauses, &mut binds, root);
        }
        let where_sql = join_where(&clauses);
        let sql = format!("SELECT COUNT(*) {AUDIT_TRACK_FROM} {where_sql}");
        let row = bind_all(sqlx::query(&sql), &binds)
            .fetch_one(self.pool())
            .await
            .map_err(db_err)?;
        row.try_get::<i64, _>(0).map_err(db_err)
    }

    async fn audit_album_rows(&self) -> CoreResult<Vec<AuditAlbumRow>> {
        let rows = sqlx::query(
            "SELECT id, album_artist, title, normalized_key, year, release_date, cover_path, \
             root_path FROM albums ORDER BY root_path",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        rows.iter()
            .map(|row| {
                let id: String = row.try_get("id").map_err(db_err)?;
                Ok(AuditAlbumRow {
                    id: parse_uuid(&id)?,
                    album_artist: row.try_get("album_artist").map_err(db_err)?,
                    title: row.try_get("title").map_err(db_err)?,
                    normalized_key: row.try_get("normalized_key").map_err(db_err)?,
                    year: row.try_get("year").map_err(db_err)?,
                    release_date: row.try_get("release_date").map_err(db_err)?,
                    cover_path: row.try_get("cover_path").map_err(db_err)?,
                    root_path: row.try_get("root_path").map_err(db_err)?,
                })
            })
            .collect()
    }

    async fn upsert_issue(&self, issue: &TagIssue) -> CoreResult<bool> {
        // ¿Existía ya la huella? (dos queries: simple y correcto, ver plan A4)
        let existing: Option<String> =
            sqlx::query_scalar("SELECT status FROM tag_issues WHERE fingerprint = ?1")
                .bind(&issue.fingerprint)
                .fetch_optional(self.pool())
                .await
                .map_err(db_err)?;

        sqlx::query(
            "INSERT INTO tag_issues (id, fingerprint, rule_id, severity, entity_kind, entity_id, \
             evidence_json, status, detected_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'open', ?8) \
             ON CONFLICT(fingerprint) DO UPDATE SET \
             detected_at = excluded.detected_at, status = 'open', resolved_at = NULL \
             WHERE tag_issues.status = 'resolved'",
        )
        .bind(issue.id.to_string())
        .bind(&issue.fingerprint)
        .bind(&issue.rule_id)
        .bind(issue.severity.as_str())
        .bind(issue.entity_kind.as_str())
        .bind(issue.entity_id.to_string())
        .bind(&issue.evidence_json)
        .bind(fmt_dt(issue.detected_at))
        .execute(self.pool())
        .await
        .map_err(db_err)?;

        Ok(existing.is_none())
    }

    async fn open_fingerprints(&self, rule_id: &str) -> CoreResult<Vec<(Uuid, String)>> {
        let rows = sqlx::query(
            "SELECT id, fingerprint FROM tag_issues WHERE rule_id = ?1 AND status = 'open'",
        )
        .bind(rule_id)
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        rows.iter()
            .map(|row| {
                let id: String = row.try_get("id").map_err(db_err)?;
                let fingerprint: String = row.try_get("fingerprint").map_err(db_err)?;
                Ok((parse_uuid(&id)?, fingerprint))
            })
            .collect()
    }

    async fn resolve_issues(&self, ids: &[Uuid]) -> CoreResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let now = fmt_dt(Utc::now());
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        for id in ids {
            sqlx::query(
                "UPDATE tag_issues SET status = 'resolved', resolved_at = ?1 \
                 WHERE id = ?2 AND status = 'open'",
            )
            .bind(&now)
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn list_issues(&self, filter: &AuditIssueFilter) -> CoreResult<Vec<TagIssue>> {
        let mut clauses: Vec<String> = Vec::new();
        let mut binds: Vec<SqlBind> = Vec::new();
        if let Some(severity) = filter.severity {
            push_text(&mut clauses, &mut binds, severity.as_str(), |ph| {
                format!("severity = {ph}")
            });
        }
        if let Some(status) = filter.status {
            push_text(&mut clauses, &mut binds, status.as_str(), |ph| {
                format!("status = {ph}")
            });
        }
        if let Some(album_id) = filter.album_id {
            push_text(&mut clauses, &mut binds, &album_id.to_string(), |ph| {
                format!(
                    "(entity_id = {ph} OR entity_id IN (SELECT id FROM tracks WHERE album_id = {ph}))"
                )
            });
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        binds.push(SqlBind::Int(filter.limit));
        let limit_ph = format!("?{}", binds.len());
        binds.push(SqlBind::Int(filter.offset));
        let offset_ph = format!("?{}", binds.len());
        let sql = format!(
            "SELECT {ISSUE_COLS} FROM tag_issues {where_sql} \
             ORDER BY CASE severity WHEN 'critical' THEN 0 WHEN 'warning' THEN 1 ELSE 2 END, \
             detected_at DESC LIMIT {limit_ph} OFFSET {offset_ph}"
        );
        let rows = bind_all(sqlx::query(&sql), &binds)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?;
        rows.iter().map(row_to_issue).collect()
    }

    async fn get_issues(&self, ids: &[Uuid]) -> CoreResult<Vec<TagIssue>> {
        // Bucle de gets individuales: N pequeño y conserva el orden pedido (ver plan A4).
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let sql = format!("SELECT {ISSUE_COLS} FROM tag_issues WHERE id = ?1");
            let row = sqlx::query(&sql)
                .bind(id.to_string())
                .fetch_optional(self.pool())
                .await
                .map_err(db_err)?;
            if let Some(row) = row {
                out.push(row_to_issue(&row)?);
            }
        }
        Ok(out)
    }

    async fn set_issue_status(
        &self,
        id: Uuid,
        status: IssueStatus,
        reason: Option<&str>,
    ) -> CoreResult<()> {
        match status {
            IssueStatus::Ignored => {
                sqlx::query(
                    "UPDATE tag_issues SET status = 'ignored', ignore_reason = ?1, \
                     resolved_at = NULL WHERE id = ?2",
                )
                .bind(reason)
                .bind(id.to_string())
                .execute(self.pool())
                .await
                .map_err(db_err)?;
            }
            IssueStatus::Resolved => {
                sqlx::query(
                    "UPDATE tag_issues SET status = 'resolved', ignore_reason = NULL, \
                     resolved_at = ?1 WHERE id = ?2",
                )
                .bind(fmt_dt(Utc::now()))
                .bind(id.to_string())
                .execute(self.pool())
                .await
                .map_err(db_err)?;
            }
            IssueStatus::Open => {
                sqlx::query(
                    "UPDATE tag_issues SET status = 'open', ignore_reason = NULL, \
                     resolved_at = NULL WHERE id = ?1",
                )
                .bind(id.to_string())
                .execute(self.pool())
                .await
                .map_err(db_err)?;
            }
        }
        Ok(())
    }

    async fn create_audit_run(&self, run: &AuditRun) -> CoreResult<()> {
        sqlx::query(
            "INSERT INTO audit_runs (id, mode, started_at, finished_at, cursor_json, \
             files_read, errors_json, issues_found) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(run.id.to_string())
        .bind(run.mode.as_str())
        .bind(fmt_dt(run.started_at))
        .bind(run.finished_at.map(fmt_dt))
        .bind(&run.cursor_json)
        .bind(run.files_read)
        .bind(&run.errors_json)
        .bind(run.issues_found)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn update_audit_run(&self, run: &AuditRun) -> CoreResult<()> {
        sqlx::query(
            "UPDATE audit_runs SET mode = ?1, started_at = ?2, finished_at = ?3, \
             cursor_json = ?4, files_read = ?5, errors_json = ?6, issues_found = ?7 \
             WHERE id = ?8",
        )
        .bind(run.mode.as_str())
        .bind(fmt_dt(run.started_at))
        .bind(run.finished_at.map(fmt_dt))
        .bind(&run.cursor_json)
        .bind(run.files_read)
        .bind(&run.errors_json)
        .bind(run.issues_found)
        .bind(run.id.to_string())
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get_audit_run(&self, id: Uuid) -> CoreResult<AuditRun> {
        let sql = format!("SELECT {RUN_COLS} FROM audit_runs WHERE id = ?1");
        let row = sqlx::query(&sql)
            .bind(id.to_string())
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Err(CoreError::NotFound(format!("audit run {id}")));
        };
        row_to_run(&row)
    }

    async fn latest_deep_cursor(&self) -> CoreResult<Option<String>> {
        sqlx::query_scalar(
            "SELECT cursor_json FROM audit_runs \
             WHERE mode = 'deep' AND cursor_json IS NOT NULL \
             ORDER BY started_at DESC LIMIT 1",
        )
        .fetch_optional(self.pool())
        .await
        .map_err(db_err)
    }

    async fn save_proposal(
        &self,
        id: Uuid,
        issue_ids: &[Uuid],
        patches_json: &str,
    ) -> CoreResult<()> {
        let ids_json = serde_json::to_string(issue_ids)
            .map_err(|e| CoreError::Database(format!("proposal ids: {e}")))?;
        sqlx::query(
            "INSERT INTO tag_proposals (id, created_at, issue_ids_json, patches_json) \
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(id.to_string())
        .bind(fmt_dt(Utc::now()))
        .bind(&ids_json)
        .bind(patches_json)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn load_proposal(&self, id: Uuid) -> CoreResult<(Vec<Uuid>, String)> {
        let row =
            sqlx::query("SELECT issue_ids_json, patches_json FROM tag_proposals WHERE id = ?1")
                .bind(id.to_string())
                .fetch_optional(self.pool())
                .await
                .map_err(db_err)?;
        let Some(row) = row else {
            return Err(CoreError::NotFound(format!("tag proposal {id}")));
        };
        let ids_json: String = row.try_get("issue_ids_json").map_err(db_err)?;
        let patches_json: String = row.try_get("patches_json").map_err(db_err)?;
        let issue_ids: Vec<Uuid> = serde_json::from_str(&ids_json)
            .map_err(|e| CoreError::Database(format!("invalid proposal ids: {e}")))?;
        Ok((issue_ids, patches_json))
    }
}
