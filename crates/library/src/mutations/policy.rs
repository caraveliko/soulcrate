use chrono::{Duration, Utc};
use soulcrate_core::{
    BackupPruneReport, CoreError, CoreResult, LibraryRepository, LibrarySafetyState,
    LibraryWriteMode, MutationFileRecord, MutationPlanCreated, MutationPlanDetail,
    MutationPlanFilter, MutationPlanPage, MutationPlanRecord, MutationPlanSummary,
};
use std::path::{Path, PathBuf};
use uuid::Uuid;

use super::io::{canonical_scope_path, dir_size};
use super::{
    DEFAULT_BACKUP_RETENTION_DAYS, LIBRARY_WRITE_MODE_KEY, MAX_BACKUP_RETENTION_DAYS,
    MUTATION_BACKUP_RETENTION_DAYS_KEY, MutationManager,
};

/// Resolves the effective write mode from app settings (`read_only` when the
/// setting is missing or corrupt).
pub(crate) async fn resolve_write_mode(
    repo: &dyn LibraryRepository,
) -> CoreResult<LibraryWriteMode> {
    let raw = repo
        .get_app_setting(LIBRARY_WRITE_MODE_KEY)
        .await?
        .unwrap_or_else(|| LibraryWriteMode::ReadOnly.as_str().to_string());
    Ok(LibraryWriteMode::from_str_lossy(&raw).unwrap_or(LibraryWriteMode::ReadOnly))
}

/// Global gate: refuses every library write while the write mode is
/// `ReadOnly`. Shared by `MutationManager` and `LibraryOrganizer` so the
/// download pipeline cannot bypass the sacred-library model.
pub(crate) async fn ensure_write_mode_allows(repo: &dyn LibraryRepository) -> CoreResult<()> {
    match resolve_write_mode(repo).await? {
        LibraryWriteMode::ApprovalRequired => Ok(()),
        LibraryWriteMode::ReadOnly => Err(CoreError::PolicyViolation(
            "La biblioteca está en modo solo lectura. Desbloquea la escritura explícitamente para poder aplicar cambios.".to_string(),
        )),
    }
}

/// Per-root gate: every path must live under a library root whose
/// per-root write permission is enabled (same `canonical_scope_path`
/// criterion used by mutation plans).
pub(crate) async fn ensure_paths_under_writable_roots(
    repo: &dyn LibraryRepository,
    paths: &[PathBuf],
) -> CoreResult<()> {
    let roots = repo.list_library_roots().await?;
    let allowed: Vec<PathBuf> = roots
        .iter()
        .filter(|root| root.write_enabled)
        .map(|root| canonical_scope_path(Path::new(&root.root_path)))
        .collect();
    for path in paths {
        let canonical = canonical_scope_path(path);
        if !allowed.iter().any(|root| canonical.starts_with(root)) {
            let root_hint = if roots.is_empty() {
                "no hay raíces de biblioteca registradas".to_string()
            } else {
                "activa el permiso de escritura de su raíz en Salud → Seguridad".to_string()
            };
            return Err(CoreError::PolicyViolation(format!(
                "la ruta no está dentro de una raíz habilitada para escritura: {} ({root_hint})",
                path.display()
            )));
        }
    }
    Ok(())
}

impl MutationManager {
    pub async fn write_mode(&self) -> CoreResult<LibraryWriteMode> {
        resolve_write_mode(self.repo.as_ref()).await
    }

    pub async fn set_write_mode(&self, mode: LibraryWriteMode) -> CoreResult<()> {
        self.repo
            .set_app_setting(LIBRARY_WRITE_MODE_KEY, mode.as_str())
            .await
    }

    pub async fn backup_retention_days(&self) -> CoreResult<u32> {
        let raw = self
            .repo
            .get_app_setting(MUTATION_BACKUP_RETENTION_DAYS_KEY)
            .await?;
        let days = raw
            .as_deref()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(DEFAULT_BACKUP_RETENTION_DAYS);
        Ok(days.min(MAX_BACKUP_RETENTION_DAYS))
    }

    pub async fn set_backup_retention_days(&self, days: u32) -> CoreResult<u32> {
        let clamped = days.min(MAX_BACKUP_RETENTION_DAYS);
        self.repo
            .set_app_setting(MUTATION_BACKUP_RETENTION_DAYS_KEY, &clamped.to_string())
            .await?;
        Ok(clamped)
    }

    pub(super) async fn ensure_writable(&self) -> CoreResult<()> {
        ensure_write_mode_allows(self.repo.as_ref()).await
    }

    /// Requires every mutation path to live under a library root whose
    /// per-root write permission is enabled.
    pub(super) async fn ensure_paths_writable(
        &self,
        files: &[MutationFileRecord],
    ) -> CoreResult<()> {
        let mut paths: Vec<PathBuf> = Vec::with_capacity(files.len().saturating_mul(2));
        for file in files {
            paths.push(PathBuf::from(&file.path));
            if let Some(after_path) = &file.after_path {
                paths.push(PathBuf::from(after_path));
            }
        }
        ensure_paths_under_writable_roots(self.repo.as_ref(), &paths).await
    }

    pub async fn safety_state(&self) -> CoreResult<LibrarySafetyState> {
        let plans = self.repo.list_mutation_plans(500).await?;
        let pending_plans =
            i64::try_from(plans.iter().filter(|p| p.status == "preview").count()).unwrap_or(0);
        let applied_plans = i64::try_from(
            plans
                .iter()
                .filter(|p| p.status == "applied" || p.status == "failed")
                .count(),
        )
        .unwrap_or(0);
        let can_undo_tags = plans
            .iter()
            .any(|p| (p.status == "applied" || p.status == "failed") && p.kind != "reorganize");
        let can_undo_reorganize = plans
            .iter()
            .any(|p| (p.status == "applied" || p.status == "failed") && p.kind == "reorganize");
        Ok(LibrarySafetyState {
            write_mode: self.write_mode().await?,
            backup_dir: self.backup_root.to_string_lossy().into_owned(),
            backup_retention_days: self.backup_retention_days().await?,
            pending_plans,
            applied_plans,
            can_undo_tags,
            can_undo_reorganize,
        })
    }

    pub async fn list_plans(&self, limit: u32) -> CoreResult<Vec<MutationPlanSummary>> {
        let plans = self.repo.list_mutation_plans(limit).await?;
        let mut out = Vec::with_capacity(plans.len());
        for plan in plans {
            let file_count = self
                .repo
                .get_mutation_plan(plan.id)
                .await?
                .map_or(0, |(_, files)| i64::try_from(files.len()).unwrap_or(0));
            out.push(MutationPlanSummary {
                id: plan.id,
                kind: plan.kind,
                status: plan.status,
                description: plan.description,
                file_count,
                created_at: plan.created_at,
                applied_at: plan.applied_at,
                undone_at: plan.undone_at,
            });
        }
        Ok(out)
    }

    /// Página de la Bitácora: resúmenes filtrados + total (spec §3.2).
    pub async fn list_plans_page(
        &self,
        filter: &MutationPlanFilter,
    ) -> CoreResult<MutationPlanPage> {
        let plans = self.repo.list_mutation_plans_page(filter).await?;
        let total = self
            .repo
            .count_mutation_plans(filter.kind.as_deref(), filter.status.as_deref())
            .await?;
        Ok(MutationPlanPage { plans, total })
    }

    /// Detalle completo de un plan para la Bitácora (spec §3.2).
    pub async fn plan_detail(&self, plan_id: Uuid) -> CoreResult<MutationPlanDetail> {
        let (plan, files) = self.get_plan(plan_id).await?;
        Ok(MutationPlanDetail { plan, files })
    }

    pub async fn get_plan(
        &self,
        plan_id: Uuid,
    ) -> CoreResult<(MutationPlanRecord, Vec<MutationFileRecord>)> {
        self.repo
            .get_mutation_plan(plan_id)
            .await?
            .ok_or_else(|| CoreError::NotFound(format!("mutation plan {plan_id} not found")))
    }

    /// Stores temporary payload bytes (cover art, etc.) outside the library
    /// under the mutation backup root.
    pub fn stage_bytes(&self, bytes: &[u8], extension: &str) -> CoreResult<PathBuf> {
        let dir = self.backup_root.join("staging");
        std::fs::create_dir_all(&dir)?;
        let ext = extension.trim_start_matches('.');
        let name = if ext.is_empty() {
            Uuid::new_v4().to_string()
        } else {
            format!("{}.{}", Uuid::new_v4(), ext)
        };
        let path = dir.join(name);
        std::fs::write(&path, bytes)?;
        Ok(path)
    }

    #[must_use]
    pub fn created_summary(plan: &MutationPlanRecord, file_count: i64) -> MutationPlanCreated {
        MutationPlanCreated {
            plan_id: plan.id,
            kind: plan.kind.clone(),
            file_count,
            description: plan.description.clone().unwrap_or_default(),
        }
    }

    /// Prunes obsolete backups: staging payloads and plan backup directories that
    /// are already undone, orphaned, or older than `retention_days`.
    ///
    /// Applied plans inside the retention window keep their backup so undo stays
    /// possible; once expired they become `expired` and are no longer undoable.
    #[allow(clippy::too_many_lines)]
    pub async fn prune_backups(&self, retention_days: u32) -> CoreResult<BackupPruneReport> {
        let days = retention_days.min(MAX_BACKUP_RETENTION_DAYS);
        let cutoff = Utc::now() - Duration::days(i64::from(days));
        let mut report = BackupPruneReport::default();
        if !self.backup_root.exists() {
            return Ok(report);
        }
        for entry in std::fs::read_dir(&self.backup_root)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "staging" {
                if !path.is_dir() {
                    continue;
                }
                for staged in std::fs::read_dir(&path)? {
                    let staged = staged?;
                    if !staged.file_type()?.is_file() {
                        continue;
                    }
                    let meta = staged.metadata()?;
                    let expired = meta
                        .modified()
                        .ok()
                        .is_none_or(|modified| chrono::DateTime::<Utc>::from(modified) < cutoff);
                    if !expired {
                        continue;
                    }
                    let size = meta.len();
                    if std::fs::remove_file(staged.path()).is_ok() {
                        report.pruned_staged_files += 1;
                        report.bytes_freed += size;
                    }
                }
                continue;
            }
            let Ok(plan_id) = Uuid::parse_str(&name) else {
                continue;
            };
            let Some((plan, files)) = self.repo.get_mutation_plan(plan_id).await? else {
                let expired = entry
                    .metadata()?
                    .modified()
                    .ok()
                    .is_none_or(|modified| chrono::DateTime::<Utc>::from(modified) < cutoff);
                if expired {
                    let size = dir_size(&path);
                    if std::fs::remove_dir_all(&path).is_ok() {
                        report.pruned_plan_dirs += 1;
                        report.bytes_freed += size;
                    }
                }
                continue;
            };
            let should_prune = match plan.status.as_str() {
                "undone" => true,
                "applied" | "failed" => plan.created_at < cutoff,
                _ => false,
            };
            if !should_prune {
                continue;
            }
            let size = dir_size(&path);
            if std::fs::remove_dir_all(&path).is_ok() {
                report.pruned_plan_dirs += 1;
                report.bytes_freed += size;
            }
            for mut file in files {
                if file.backup_path.take().is_some() {
                    self.repo.save_mutation_file(&file).await?;
                }
            }
            if plan.status == "applied" || plan.status == "failed" {
                self.repo
                    .update_mutation_plan_status(plan_id, "expired")
                    .await?;
            }
        }
        Ok(report)
    }
}
