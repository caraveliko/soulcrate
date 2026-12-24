use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

// --- Fase 4.1: seguridad de biblioteca (modo escritura, planes, auditoría) ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryWriteMode {
    #[default]
    ReadOnly,
    ApprovalRequired,
}

impl LibraryWriteMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::ApprovalRequired => "approval_required",
        }
    }

    #[must_use]
    pub fn from_str_lossy(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "read_only" => Some(Self::ReadOnly),
            "approval_required" => Some(Self::ApprovalRequired),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibrarySafetyState {
    pub write_mode: LibraryWriteMode,
    pub backup_dir: String,
    pub backup_retention_days: u32,
    pub pending_plans: i64,
    pub applied_plans: i64,
    pub can_undo_tags: bool,
    pub can_undo_reorganize: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetLibraryWriteModeRequest {
    pub write_mode: LibraryWriteMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetLibraryRootWriteRequest {
    pub root_path: String,
    pub write_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetBackupRetentionRequest {
    pub retention_days: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupPruneReport {
    pub pruned_plan_dirs: usize,
    pub pruned_staged_files: usize,
    pub bytes_freed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyMutationPlanRequest {
    pub plan_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MutationPlanRecord {
    pub id: Uuid,
    pub kind: String,
    pub status: String,
    pub description: Option<String>,
    pub payload_json: String,
    pub created_at: DateTime<Utc>,
    pub applied_at: Option<DateTime<Utc>>,
    pub undone_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationFileRecord {
    pub plan_id: Uuid,
    pub position: i64,
    pub path: String,
    pub action: String,
    pub before_hash: Option<String>,
    pub before_size: Option<i64>,
    pub before_mtime_ns: Option<i64>,
    pub backup_path: Option<String>,
    pub after_path: Option<String>,
    pub after_hash: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationPlanSummary {
    pub id: Uuid,
    pub kind: String,
    pub status: String,
    pub description: Option<String>,
    pub file_count: i64,
    pub created_at: DateTime<Utc>,
    pub applied_at: Option<DateTime<Utc>>,
    pub undone_at: Option<DateTime<Utc>>,
}

/// Filtro del listado paginado de la Bitácora (spec 2026-12-24 §3.2).
/// `limit`/`offset` obligatorios; `kind`/`status` opcionales (None = todos).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationPlanFilter {
    pub limit: u32,
    pub offset: u32,
    pub kind: Option<String>,
    pub status: Option<String>,
}

/// Página de resúmenes + total filtrado (para paginar sin N+1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationPlanPage {
    pub plans: Vec<MutationPlanSummary>,
    pub total: i64,
}

/// Detalle completo de un plan: registro + ficheros con respaldo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MutationPlanDetail {
    pub plan: MutationPlanRecord,
    pub files: Vec<MutationFileRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationPlanCreated {
    pub plan_id: Uuid,
    pub kind: String,
    pub file_count: i64,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationUndoReport {
    pub plan_id: Option<Uuid>,
    pub restored_files: usize,
    pub moved_back_files: usize,
    pub removed_files: usize,
    pub reindexed_dirs: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedEdit {
    pub path: String,
    #[serde(default)]
    pub set_fields: BTreeMap<String, String>,
    #[serde(default)]
    pub remove_fields: Vec<String>,
    #[serde(default)]
    pub cover_file: Option<String>,
    #[serde(default)]
    pub cover_mime: Option<String>,
    #[serde(default)]
    pub remove_cover: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedMove {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedCreate {
    pub path: String,
    pub source_file: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationOperations {
    #[serde(default)]
    pub edits: Vec<PlannedEdit>,
    #[serde(default)]
    pub moves: Vec<PlannedMove>,
    #[serde(default)]
    pub creates: Vec<PlannedCreate>,
    #[serde(default)]
    pub skipped_files: usize,
    #[serde(default)]
    pub context_json: String,
}
