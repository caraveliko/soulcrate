use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Severidad de una incidencia de salud de tags (spec 2026-12-23 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditSeverity {
    Critical,
    Warning,
    Info,
}

impl AuditSeverity {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

/// Estado del ciclo de vida de una incidencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    Open,
    Ignored,
    Resolved,
}

impl IssueStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Ignored => "ignored",
            Self::Resolved => "resolved",
        }
    }
}

/// Entidad afectada por una incidencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Track,
    Album,
}

impl EntityKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
        }
    }
}

/// Velocidad del audit: instantáneo (solo SQL) o profundo (lectura de ficheros).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditMode {
    Instant,
    Deep,
}

impl AuditMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Instant => "instant",
            Self::Deep => "deep",
        }
    }
}

/// Incidencia de salud de tags persistida (tabla `tag_issues`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TagIssue {
    pub id: Uuid,
    pub fingerprint: String,
    pub rule_id: String,
    pub severity: AuditSeverity,
    pub entity_kind: EntityKind,
    pub entity_id: Uuid,
    pub evidence_json: String,
    pub status: IssueStatus,
    pub ignore_reason: Option<String>,
    pub detected_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

/// Registro de una ejecución del audit (tabla `audit_runs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditRun {
    pub id: Uuid,
    pub mode: AuditMode,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub cursor_json: Option<String>,
    pub files_read: i64,
    pub errors_json: String,
    pub issues_found: i64,
}

/// Cursor de reanudación del audit profundo (lote E, spec §2.2).
///
/// Se serializa como JSON en `audit_runs.cursor_json` del run pausado;
/// `latest_deep_cursor` lo devuelve para continuar la cadena (la reanudación
/// crea un run nuevo que continúa desde `last_track_id`). `processed` y
/// `errors` son acumulativos de toda la cadena pausa/reanudación.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditDeepCursor {
    /// Run que produjo este cursor (trazabilidad de la cadena).
    pub run_id: Uuid,
    /// Última pista procesada; la paginación continúa con `id > last_track_id`
    /// (los id son UUID v4 TEXT: orden lexicográfico estable).
    pub last_track_id: Uuid,
    /// Pistas procesadas hasta ahora (acumulativo entre runs de la cadena).
    pub processed: u64,
    /// Errores por fichero coleccionados hasta ahora (nunca abortan el run).
    pub errors: Vec<String>,
}

/// Filtros + paginación para listar incidencias.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AuditIssueFilter {
    pub severity: Option<AuditSeverity>,
    pub status: Option<IssueStatus>,
    pub album_id: Option<Uuid>,
    pub limit: i64,
    pub offset: i64,
}

/// Fila plana de tracks para las reglas (proyección SQL, sin joins).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditTrackRow {
    pub id: Uuid,
    pub album_id: Uuid,
    pub disc_number: i32,
    pub track_number: i32,
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
    pub file_path: String,
    pub file_size_bytes: i64,
    pub file_mtime_unix: i64,
}

/// Fila plana de albums para las reglas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditAlbumRow {
    pub id: Uuid,
    pub album_artist: String,
    pub title: String,
    pub normalized_key: String,
    pub year: Option<i32>,
    pub release_date: Option<String>,
    pub cover_path: Option<String>,
    pub root_path: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};

    fn sample_issue() -> Result<TagIssue, Box<dyn std::error::Error>> {
        Ok(TagIssue {
            id: Uuid::new_v4(),
            fingerprint: "0f1e2d3c4b5a6978".to_string(),
            rule_id: "R01".to_string(),
            severity: AuditSeverity::Critical,
            entity_kind: EntityKind::Track,
            entity_id: Uuid::new_v4(),
            evidence_json: r#"{"field":"title","value":""}"#.to_string(),
            status: IssueStatus::Open,
            ignore_reason: None,
            detected_at: DateTime::parse_from_rfc3339("2026-12-23T21:54:00Z")?.with_timezone(&Utc),
            resolved_at: None,
        })
    }

    fn sample_run() -> Result<AuditRun, Box<dyn std::error::Error>> {
        Ok(AuditRun {
            id: Uuid::new_v4(),
            mode: AuditMode::Deep,
            started_at: DateTime::parse_from_rfc3339("2026-12-23T22:00:00Z")?.with_timezone(&Utc),
            finished_at: Some(
                DateTime::parse_from_rfc3339("2026-12-23T22:05:00Z")?.with_timezone(&Utc),
            ),
            cursor_json: Some("/music/Portishead/Dummy/01 - Mysterons.flac".to_string()),
            files_read: 12,
            errors_json: "[]".to_string(),
            issues_found: 3,
        })
    }

    #[test]
    fn tag_issue_serde_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        let issue = sample_issue()?;
        let json = serde_json::to_string(&issue)?;
        let back: TagIssue = serde_json::from_str(&json)?;
        assert_eq!(issue, back);
        Ok(())
    }

    #[test]
    fn audit_run_serde_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        let run = sample_run()?;
        let json = serde_json::to_string(&run)?;
        let back: AuditRun = serde_json::from_str(&json)?;
        assert_eq!(run, back);
        Ok(())
    }

    #[test]
    fn enum_str_values_match_sql_check_constraints() {
        assert_eq!(AuditSeverity::Critical.as_str(), "critical");
        assert_eq!(AuditSeverity::Warning.as_str(), "warning");
        assert_eq!(AuditSeverity::Info.as_str(), "info");
        assert_eq!(IssueStatus::Open.as_str(), "open");
        assert_eq!(IssueStatus::Ignored.as_str(), "ignored");
        assert_eq!(IssueStatus::Resolved.as_str(), "resolved");
        assert_eq!(EntityKind::Track.as_str(), "track");
        assert_eq!(EntityKind::Album.as_str(), "album");
        assert_eq!(AuditMode::Instant.as_str(), "instant");
        assert_eq!(AuditMode::Deep.as_str(), "deep");
    }

    #[test]
    fn audit_deep_cursor_serde_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        let cursor = AuditDeepCursor {
            run_id: Uuid::new_v4(),
            last_track_id: Uuid::new_v4(),
            processed: 15,
            errors: vec!["/music/x.flac: no se puede leer".to_string()],
        };
        let json = serde_json::to_string(&cursor)?;
        let back: AuditDeepCursor = serde_json::from_str(&json)?;
        assert_eq!(cursor, back);
        Ok(())
    }
}
