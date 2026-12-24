use soulcrate_core::{LibraryRepository, MetadataStore};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

mod io;
mod plan;
mod policy;

// Write gates shared with `LibraryOrganizer` (sacred-library model): the
// download pipeline import must honour the same policy as mutation plans.
pub(crate) use policy::{ensure_paths_under_writable_roots, ensure_write_mode_allows};

/// Setting key storing `LibraryWriteMode` (`read_only` by default).
pub const LIBRARY_WRITE_MODE_KEY: &str = "library_write_mode";

/// Setting key storing how many days backups of applied/failed plans are kept.
pub const MUTATION_BACKUP_RETENTION_DAYS_KEY: &str = "mutation_backup_retention_days";

/// Default retention for mutation backups (30 days).
pub const DEFAULT_BACKUP_RETENTION_DAYS: u32 = 30;

/// Maximum accepted retention value (10 years) to avoid nonsense timestamps.
pub const MAX_BACKUP_RETENTION_DAYS: u32 = 3_650;

#[derive(Debug, Clone, Default)]
pub struct MutationApplyOutcome {
    pub plan_id: Uuid,
    pub applied_edits: usize,
    pub moved_files: usize,
    pub created_files: usize,
    pub skipped_files: usize,
    pub embedded_cover: bool,
    pub reindexed_dirs: usize,
    pub exported_paths: Vec<PathBuf>,
    pub errors: Vec<String>,
}

impl MutationApplyOutcome {
    #[must_use]
    pub const fn applied_files(&self) -> usize {
        self.applied_edits + self.moved_files
    }
}

/// Central gate for every library file mutation.
///
/// Plans are persisted before anything is touched; applying a plan requires an
/// explicit write mode, validates that files did not change since preview,
/// keeps byte-level backups, writes through temporary files and records a
/// durable undo journal in SQLite.
pub struct MutationManager {
    pub(super) metadata: Arc<dyn MetadataStore>,
    pub(super) repo: Arc<dyn LibraryRepository>,
    pub(super) backup_root: PathBuf,
}

impl MutationManager {
    #[must_use]
    pub fn new(
        metadata: Arc<dyn MetadataStore>,
        repo: Arc<dyn LibraryRepository>,
        backup_root: PathBuf,
    ) -> Self {
        Self {
            metadata,
            repo,
            backup_root,
        }
    }

    #[must_use]
    pub fn backup_root(&self) -> &Path {
        &self.backup_root
    }

    #[must_use]
    pub fn repo(&self) -> &Arc<dyn LibraryRepository> {
        &self.repo
    }

    #[must_use]
    pub fn metadata(&self) -> &Arc<dyn MetadataStore> {
        &self.metadata
    }
}
