use crate::fs_ops::{atomic_move, compute_xxh3_file};
use crate::scanner::LibraryScanner;
use chrono::Utc;
use soulcrate_core::{
    CoreError, CoreResult, MutationFileRecord, MutationOperations, MutationPlanRecord,
    MutationUndoReport, PlannedEdit,
};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

use super::io::{
    apply_edit_atomic, cleanup_staged_payload, file_stat, restore_backup_atomic, touched_dirs,
    validate_plan_files, write_file_atomic,
};
use super::{MutationApplyOutcome, MutationManager};

/// Igualdad de valores de tag: coincidencia literal o, si ambos lados son
/// números, igualdad numérica. lofty re-escribe los campos numéricos
/// (TRACKNUMBER, DATE…) como número y la re-lectura pierde el padding
/// ("01" → "1"); eso NO es un mismatch (desviación documentada del plan:
/// la comparación estricta rompía los flujos legítimos existentes).
fn tag_values_equal(expected: &str, got: &str) -> bool {
    if expected == got {
        return true;
    }
    match (expected.trim().parse::<i64>(), got.trim().parse::<i64>()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Compara los campos pretendidos con lo realmente leído tras escribir
/// (verificación de re-lectura, spec §4.2). Devuelve descripciones de
/// mismatch (vacío = todo correcto). El editor lee y escribe claves
/// canónicas (TITLE, ARTIST, DATE…): las CLAVES se comparan tal cual, sin
/// normalizar; los VALORES admiten igualdad numérica (`tag_values_equal`).
#[must_use]
pub(crate) fn verify_written_fields(
    path: &str,
    expected: &std::collections::BTreeMap<String, String>,
    actual: &std::collections::BTreeMap<String, Vec<String>>,
) -> Vec<String> {
    let mut mismatches = Vec::new();
    for (field, value) in expected {
        let got = actual.get(field).map(|v| v.join("; "));
        let ok = got.as_deref().is_some_and(|g| tag_values_equal(value, g));
        if !ok {
            mismatches.push(format!(
                "{path}: campo '{field}' esperaba '{value}', leído '{got:?}'"
            ));
        }
    }
    mismatches
}

impl MutationManager {
    #[allow(clippy::too_many_lines)]
    pub async fn create_plan(
        &self,
        kind: &str,
        description: &str,
        ops: MutationOperations,
    ) -> CoreResult<MutationPlanRecord> {
        let plan_id = Uuid::new_v4();
        let mut files = Vec::new();
        let mut position = 0_i64;
        let mut edited_paths = HashSet::new();
        let mut destinations = HashSet::new();

        for edit in &ops.edits {
            let path = PathBuf::from(&edit.path);
            if !edited_paths.insert(edit.path.clone()) {
                return Err(CoreError::InvalidInput(format!(
                    "duplicate edit for {}",
                    edit.path
                )));
            }
            let stat = file_stat(&path)?.ok_or_else(|| {
                CoreError::NotFound(format!("file not found: {}", path.display()))
            })?;
            let before_hash = Some(compute_xxh3_file(&path).await?);
            files.push(MutationFileRecord {
                plan_id,
                position,
                path: edit.path.clone(),
                action: "edit".to_string(),
                before_hash,
                before_size: Some(stat.0),
                before_mtime_ns: Some(stat.1),
                backup_path: None,
                after_path: Some(edit.path.clone()),
                after_hash: None,
                status: "pending".to_string(),
            });
            position += 1;
        }

        for mv in &ops.moves {
            let from = PathBuf::from(&mv.from);
            let to = PathBuf::from(&mv.to);
            if from == to {
                return Err(CoreError::InvalidInput(format!(
                    "source and destination are identical: {}",
                    from.display()
                )));
            }
            if edited_paths.contains(&mv.from) {
                return Err(CoreError::InvalidInput(format!(
                    "file is both edited and moved in one plan: {}",
                    mv.from
                )));
            }
            if !destinations.insert(mv.to.clone()) {
                return Err(CoreError::InvalidInput(format!(
                    "duplicate destination in plan: {}",
                    mv.to
                )));
            }
            let stat = file_stat(&from)?.ok_or_else(|| {
                CoreError::NotFound(format!("file not found: {}", from.display()))
            })?;
            if file_stat(&to)?.is_some() {
                return Err(CoreError::PolicyViolation(format!(
                    "destination already exists: {}",
                    to.display()
                )));
            }
            let before_hash = Some(compute_xxh3_file(&from).await?);
            files.push(MutationFileRecord {
                plan_id,
                position,
                path: mv.from.clone(),
                action: "move".to_string(),
                before_hash,
                before_size: Some(stat.0),
                before_mtime_ns: Some(stat.1),
                backup_path: None,
                after_path: Some(mv.to.clone()),
                after_hash: None,
                status: "pending".to_string(),
            });
            position += 1;
        }

        for create in &ops.creates {
            let path = PathBuf::from(&create.path);
            let source = Path::new(&create.source_file);
            if !source.is_file() {
                return Err(CoreError::NotFound(format!(
                    "staged payload not found: {}",
                    source.display()
                )));
            }
            if !destinations.insert(create.path.clone()) {
                return Err(CoreError::InvalidInput(format!(
                    "duplicate destination in plan: {}",
                    create.path
                )));
            }
            let stat = file_stat(&path)?;
            let before_hash = if stat.is_some() {
                Some(compute_xxh3_file(&path).await?)
            } else {
                None
            };
            files.push(MutationFileRecord {
                plan_id,
                position,
                path: create.path.clone(),
                action: "create".to_string(),
                before_hash,
                before_size: stat.map(|s| s.0),
                before_mtime_ns: stat.map(|s| s.1),
                backup_path: None,
                after_path: Some(create.path.clone()),
                after_hash: None,
                status: "pending".to_string(),
            });
            position += 1;
        }

        let payload_json = serde_json::to_string(&ops)
            .map_err(|e| CoreError::Internal(format!("serialize mutation plan: {e}")))?;
        let plan = MutationPlanRecord {
            id: plan_id,
            kind: kind.to_string(),
            status: "preview".to_string(),
            description: Some(description.to_string()),
            payload_json,
            created_at: Utc::now(),
            applied_at: None,
            undone_at: None,
        };
        self.repo.insert_mutation_plan(&plan, &files).await?;
        Ok(plan)
    }

    pub async fn apply_plan(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<MutationApplyOutcome> {
        self.ensure_writable().await?;
        let (plan, mut files) = self.get_plan(plan_id).await?;
        if plan.status != "preview" {
            return Err(CoreError::InvalidInput(format!(
                "mutation plan is not pending (status: {})",
                plan.status
            )));
        }
        let ops: MutationOperations = serde_json::from_str(&plan.payload_json)
            .map_err(|e| CoreError::Internal(format!("invalid mutation payload: {e}")))?;
        self.ensure_paths_writable(&files).await?;
        if let Err(err) = validate_plan_files(&ops, &files) {
            let _ = self
                .repo
                .update_mutation_plan_status(plan_id, "failed")
                .await;
            return Err(err);
        }
        self.repo
            .update_mutation_plan_status(plan_id, "applying")
            .await?;

        let plan_dir = self.backup_root.join(plan_id.to_string());
        std::fs::create_dir_all(&plan_dir)?;
        if let Err(err) = self.backup_plan_files(&mut files, &plan_dir).await {
            let _ = std::fs::remove_dir_all(&plan_dir);
            let _ = self
                .repo
                .update_mutation_plan_status(plan_id, "failed")
                .await;
            cleanup_staged_payload(&self.backup_root, &plan.payload_json);
            return Err(err);
        }

        let mut outcome = MutationApplyOutcome {
            plan_id,
            skipped_files: ops.skipped_files,
            embedded_cover: ops.edits.iter().any(|e| e.cover_file.is_some()),
            ..Default::default()
        };
        let mut executed: Vec<usize> = Vec::new();
        let result = self
            .execute_plan_ops(&ops, &mut files, &mut outcome, &mut executed)
            .await;
        if let Err(err) = result {
            let rollback_errors = self
                .rollback_plan_ops(&ops, &mut files, &executed, &plan_dir)
                .await;
            let _ = self
                .repo
                .update_mutation_plan_status(plan_id, "failed")
                .await;
            cleanup_staged_payload(&self.backup_root, &plan.payload_json);
            if rollback_errors.is_empty() {
                return Err(err);
            }
            return Err(CoreError::Internal(format!(
                "{err}; errores de rollback: {}",
                rollback_errors.join("; ")
            )));
        }

        cleanup_staged_payload(&self.backup_root, &plan.payload_json);
        outcome.reindexed_dirs = self.reindex_dirs(touched_dirs(&ops), scanner).await?;
        self.repo
            .update_mutation_plan_status(plan_id, "applied")
            .await?;
        if let Ok(days) = self.backup_retention_days().await {
            let _ = self.prune_backups(days).await;
        }
        Ok(outcome)
    }

    async fn backup_plan_files(
        &self,
        files: &mut [MutationFileRecord],
        plan_dir: &Path,
    ) -> CoreResult<()> {
        for file in files.iter_mut() {
            let src = Path::new(&file.path);
            let Some(_) = file_stat(src)? else {
                continue;
            };
            let current_hash = compute_xxh3_file(src).await?;
            if let Some(expected) = &file.before_hash
                && *expected != current_hash
            {
                return Err(CoreError::PolicyViolation(format!(
                    "el contenido del archivo cambió desde la vista previa: {}",
                    src.display()
                )));
            }
            let file_name = src.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            let backup = plan_dir.join(format!("{:04}-{}", file.position, file_name));
            tokio::fs::copy(src, &backup).await?;
            let perms = std::fs::metadata(src)?.permissions();
            let _ = std::fs::set_permissions(&backup, perms);
            let backup_hash = compute_xxh3_file(&backup).await?;
            if backup_hash != current_hash {
                return Err(CoreError::Integrity(format!(
                    "la copia de seguridad no coincide con el original: {}",
                    src.display()
                )));
            }
            file.before_hash = Some(current_hash);
            file.backup_path = Some(backup.to_string_lossy().into_owned());
            self.repo.save_mutation_file(file).await?;
        }
        Ok(())
    }

    async fn execute_plan_ops(
        &self,
        ops: &MutationOperations,
        files: &mut [MutationFileRecord],
        outcome: &mut MutationApplyOutcome,
        executed: &mut Vec<usize>,
    ) -> CoreResult<()> {
        for (i, edit) in ops.edits.iter().enumerate() {
            apply_edit_atomic(self.metadata.as_ref(), edit, outcome.plan_id, i)?;
            // Verificación de re-lectura (spec §4.2), solo para edits de tags:
            // si lo leído no coincide con lo pretendido, se restaura ESTE
            // fichero desde su backup (la misma primitiva que usa `undo_plan`)
            // y el lote continúa con los demás (informe por fichero, spec §6).
            if !edit.set_fields.is_empty() {
                let mismatches = self.verify_tag_edit(edit);
                if !mismatches.is_empty() {
                    self.restore_after_mismatch(&mut files[i], edit, mismatches, outcome)
                        .await?;
                    continue;
                }
            }
            let after_hash = compute_xxh3_file(Path::new(&edit.path)).await?;
            files[i].after_hash = Some(after_hash);
            files[i].status = "applied".to_string();
            self.repo.save_mutation_file(&files[i]).await?;
            executed.push(i);
            outcome.applied_edits += 1;
        }

        let move_offset = ops.edits.len();
        for (i, mv) in ops.moves.iter().enumerate() {
            atomic_move(Path::new(&mv.from), Path::new(&mv.to)).await?;
            let idx = move_offset + i;
            let after_hash = compute_xxh3_file(Path::new(&mv.to)).await?;
            files[idx].after_hash = Some(after_hash);
            files[idx].status = "applied".to_string();
            self.repo.save_mutation_file(&files[idx]).await?;
            executed.push(idx);
            outcome.moved_files += 1;
        }

        let create_offset = ops.edits.len() + ops.moves.len();
        for (i, create) in ops.creates.iter().enumerate() {
            let after_hash =
                write_file_atomic(Path::new(&create.source_file), Path::new(&create.path)).await?;
            let idx = create_offset + i;
            files[idx].after_hash = Some(after_hash);
            files[idx].status = "applied".to_string();
            self.repo.save_mutation_file(&files[idx]).await?;
            executed.push(idx);
            outcome.created_files += 1;
            outcome.exported_paths.push(PathBuf::from(&create.path));
        }
        Ok(())
    }

    /// Re-lectura de verificación (spec §4.2): compara los campos pretendidos
    /// del edit con lo que el store devuelve tras la escritura. Un fallo de
    /// lectura también cuenta como fallo de verificación: sin re-lectura no
    /// hay confirmación de que el fichero quedó como se pretendía.
    fn verify_tag_edit(&self, edit: &PlannedEdit) -> Vec<String> {
        match self.metadata.read_extended_tags(Path::new(&edit.path)) {
            Ok(actual) => verify_written_fields(&edit.path, &edit.set_fields, &actual),
            Err(e) => vec![format!(
                "{}: verificación de re-lectura fallida: {e}",
                edit.path
            )],
        }
    }

    /// Restaura un fichero cuya verificación falló desde su backup con la
    /// misma primitiva que `undo_plan` (`restore_backup_atomic`), lo marca
    /// como fallido y añade los mismatches al informe. El backup NO se borra:
    /// el plan sigue siendo deshacible y auditable (spec §6).
    async fn restore_after_mismatch(
        &self,
        file: &mut MutationFileRecord,
        edit: &PlannedEdit,
        mismatches: Vec<String>,
        outcome: &mut MutationApplyOutcome,
    ) -> CoreResult<()> {
        match file.backup_path.clone() {
            Some(backup) => {
                if let Err(e) =
                    restore_backup_atomic(Path::new(&backup), Path::new(&edit.path)).await
                {
                    outcome.errors.push(format!(
                        "{}: la restauración automática falló: {e}",
                        edit.path
                    ));
                }
            }
            None => outcome.errors.push(format!(
                "{}: falta la copia de seguridad; no se restaura",
                edit.path
            )),
        }
        // `after_hash` se deja a None: el fichero ya no refleja una escritura
        // aplicada y `undo_plan` volverá a restaurarlo desde el backup sin
        // comprobaciones de hash (idempotente).
        file.after_hash = None;
        file.status = "failed".to_string();
        self.repo.save_mutation_file(file).await?;
        outcome.errors.extend(mismatches);
        Ok(())
    }

    async fn rollback_plan_ops(
        &self,
        ops: &MutationOperations,
        files: &mut [MutationFileRecord],
        executed: &[usize],
        plan_dir: &Path,
    ) -> Vec<String> {
        let mut errors = Vec::new();
        for &idx in executed.iter().rev() {
            let action = files[idx].action.clone();
            let path = PathBuf::from(&files[idx].path);
            let result: CoreResult<()> = match action.as_str() {
                "edit" => {
                    if let Some(backup) = files[idx].backup_path.clone() {
                        restore_backup_atomic(Path::new(&backup), &path).await
                    } else {
                        Ok(())
                    }
                }
                "move" => {
                    if let Some(to) = files[idx].after_path.clone()
                        && Path::new(&to).exists()
                    {
                        atomic_move(Path::new(&to), &path).await.map(|_| ())
                    } else {
                        Ok(())
                    }
                }
                "create" => {
                    if let Some(backup) = files[idx].backup_path.clone() {
                        restore_backup_atomic(Path::new(&backup), &path).await
                    } else if path.exists() {
                        tokio::fs::remove_file(&path).await.map_err(CoreError::Io)
                    } else {
                        Ok(())
                    }
                }
                _ => Ok(()),
            };
            if let Err(e) = result {
                errors.push(format!("{}: {e}", path.display()));
            }
            files[idx].status = "failed".to_string();
            let _ = self.repo.save_mutation_file(&files[idx]).await;
        }
        let _ = (ops, plan_dir);
        errors
    }

    async fn reindex_dirs(
        &self,
        dirs: BTreeSet<PathBuf>,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<usize> {
        let Some(scanner) = scanner else {
            return Ok(0);
        };
        let mut count = 0usize;
        for dir in dirs {
            let dir_str = dir.to_string_lossy();
            if self.repo.has_album_root(&dir_str).await? && dir.is_dir() {
                scanner.scan_directory_force(&dir).await?;
                count += 1;
            }
        }
        Ok(count)
    }

    pub async fn find_undoable_plan(
        &self,
        only_kind: Option<&str>,
        exclude_kind: Option<&str>,
    ) -> CoreResult<Option<MutationPlanRecord>> {
        let plans = self.repo.list_mutation_plans(200).await?;
        Ok(plans.into_iter().find(|plan| {
            (plan.status == "applied" || plan.status == "failed")
                && only_kind.is_none_or(|kind| plan.kind == kind)
                && exclude_kind.is_none_or(|kind| plan.kind != kind)
        }))
    }

    pub async fn undo_last(
        &self,
        only_kind: Option<&str>,
        exclude_kind: Option<&str>,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<MutationUndoReport> {
        let Some(plan) = self.find_undoable_plan(only_kind, exclude_kind).await? else {
            return Err(CoreError::NotFound("nothing to undo".to_string()));
        };
        self.undo_plan(plan.id, scanner).await
    }

    #[allow(clippy::too_many_lines, unused_assignments)]
    pub async fn undo_plan(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<MutationUndoReport> {
        self.ensure_writable().await?;
        let (plan, mut files) = self.get_plan(plan_id).await?;
        if plan.status != "applied" && plan.status != "failed" {
            return Err(CoreError::InvalidInput(format!(
                "mutation plan cannot be undone (status: {})",
                plan.status
            )));
        }
        self.ensure_paths_writable(&files).await?;
        let mut report = MutationUndoReport {
            plan_id: Some(plan_id),
            ..Default::default()
        };
        let mut touched = BTreeSet::new();

        for idx in (0..files.len()).rev() {
            if files[idx].status == "restored" {
                continue;
            }
            let file = files[idx].clone();
            let path = PathBuf::from(&file.path);
            let mut ok = false;
            match file.action.as_str() {
                "edit" => {
                    let Some(backup) = file.backup_path.clone() else {
                        report
                            .errors
                            .push(format!("{}: falta la copia de seguridad", path.display()));
                        continue;
                    };
                    if path.exists()
                        && let Some(after_hash) = &file.after_hash
                    {
                        match compute_xxh3_file(&path).await {
                            Ok(current) if current != *after_hash => {
                                report.errors.push(format!(
                                    "{}: el archivo cambió después de aplicar el plan; no se restaura",
                                    path.display()
                                ));
                                continue;
                            }
                            Err(e) => {
                                report.errors.push(format!("{}: {e}", path.display()));
                                continue;
                            }
                            Ok(_) => {}
                        }
                    }
                    if let Err(e) = restore_backup_atomic(Path::new(&backup), &path).await {
                        report.errors.push(format!("{}: {e}", path.display()));
                        continue;
                    }
                    if let Some(expected) = &file.before_hash
                        && let Ok(restored) = compute_xxh3_file(&path).await
                        && restored != *expected
                    {
                        report.errors.push(format!(
                            "{}: la restauración no coincide con el hash original",
                            path.display()
                        ));
                        continue;
                    }
                    report.restored_files += 1;
                    if let Some(parent) = path.parent() {
                        touched.insert(parent.to_path_buf());
                    }
                    ok = true;
                }
                "move" => {
                    let to = PathBuf::from(file.after_path.as_deref().unwrap_or(&file.path));
                    if to.exists() {
                        if let Some(expected) = &file.after_hash
                            && let Ok(current) = compute_xxh3_file(&to).await
                            && current != *expected
                        {
                            report.errors.push(format!(
                                "{}: el archivo cambió después de aplicar el plan; no se mueve",
                                to.display()
                            ));
                            continue;
                        }
                        if let Err(e) = atomic_move(&to, &path).await {
                            report.errors.push(format!("{}: {e}", to.display()));
                            continue;
                        }
                        report.moved_back_files += 1;
                        if let Some(parent) = path.parent() {
                            touched.insert(parent.to_path_buf());
                        }
                        if let Some(parent) = to.parent() {
                            touched.insert(parent.to_path_buf());
                        }
                        ok = true;
                    } else if path.exists() {
                        ok = true;
                    } else {
                        report.errors.push(format!(
                            "{}: no existe ni el destino ni el origen",
                            to.display()
                        ));
                        continue;
                    }
                }
                "create" => {
                    let dest = PathBuf::from(file.after_path.as_deref().unwrap_or(&file.path));
                    if dest.exists() {
                        if let Some(expected) = &file.after_hash
                            && let Ok(current) = compute_xxh3_file(&dest).await
                            && current != *expected
                        {
                            report.errors.push(format!(
                                "{}: el archivo cambió después de aplicar el plan; no se elimina",
                                dest.display()
                            ));
                            continue;
                        }
                        if let Some(backup) = file.backup_path.clone() {
                            if let Err(e) = restore_backup_atomic(Path::new(&backup), &dest).await {
                                report.errors.push(format!("{}: {e}", dest.display()));
                                continue;
                            }
                            report.restored_files += 1;
                        } else if let Err(e) = tokio::fs::remove_file(&dest).await {
                            report.errors.push(format!("{}: {e}", dest.display()));
                            continue;
                        } else {
                            report.removed_files += 1;
                        }
                    } else if let Some(backup) = file.backup_path.clone() {
                        if let Err(e) = restore_backup_atomic(Path::new(&backup), &dest).await {
                            report.errors.push(format!("{}: {e}", dest.display()));
                            continue;
                        }
                        report.restored_files += 1;
                    }
                    if let Some(parent) = dest.parent() {
                        touched.insert(parent.to_path_buf());
                    }
                    ok = true;
                }
                _ => ok = true,
            }
            if ok {
                files[idx].status = "restored".to_string();
                self.repo.save_mutation_file(&files[idx]).await?;
            }
        }

        report.reindexed_dirs = self.reindex_dirs(touched, scanner).await?;
        if report.errors.is_empty() {
            self.repo
                .update_mutation_plan_status(plan_id, "undone")
                .await?;
            // A successful undo is final: backups and staged payloads are no longer
            // needed and are removed immediately to avoid unbounded accumulation.
            let plan_dir = self.backup_root.join(plan_id.to_string());
            let _ = tokio::fs::remove_dir_all(&plan_dir).await;
            for file in &mut files {
                if file.backup_path.take().is_some() {
                    let _ = self.repo.save_mutation_file(file).await;
                }
            }
            cleanup_staged_payload(&self.backup_root, &plan.payload_json);
            if let Ok(days) = self.backup_retention_days().await {
                let _ = self.prune_backups(days).await;
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::verify_written_fields;
    use std::collections::BTreeMap;

    fn expected(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    fn actual(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        pairs
            .iter()
            .map(|(k, v)| {
                (
                    (*k).to_string(),
                    v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(),
                )
            })
            .collect()
    }

    #[test]
    fn valores_iguales_sin_mismatch() {
        let mismatches = verify_written_fields(
            "/m/a.flac",
            &expected(&[("TITLE", "Dirty Title"), ("GENRE", "Rock")]),
            &actual(&[("TITLE", &["Dirty Title"]), ("GENRE", &["Rock"])]),
        );
        assert_eq!(mismatches, [] as [String; 0]);
    }

    #[test]
    fn valor_distinto_produce_un_mismatch() {
        let mismatches = verify_written_fields(
            "/m/a.flac",
            &expected(&[("TITLE", "Dirty Title")]),
            &actual(&[("TITLE", &["VALOR CORRUPTO"])]),
        );
        assert_eq!(mismatches.len(), 1);
        assert!(mismatches[0].contains("/m/a.flac"));
        assert!(mismatches[0].contains("TITLE"));
        assert!(mismatches[0].contains("VALOR CORRUPTO"));
    }

    #[test]
    fn campo_ausente_produce_mismatch() {
        let mismatches = verify_written_fields(
            "/m/a.flac",
            &expected(&[("TITLE", "X")]),
            &actual(&[("ARTIST", &["X"])]),
        );
        assert_eq!(mismatches.len(), 1);
        assert!(mismatches[0].contains("TITLE"));
    }

    #[test]
    fn campo_extra_no_produce_mismatch() {
        // Solo se verifican los campos pretendidos; otros tags presentes en el
        // fichero no cuentan.
        let mismatches = verify_written_fields(
            "/m/a.flac",
            &expected(&[("TITLE", "X")]),
            &actual(&[("TITLE", &["X"]), ("ARTIST", &["Y"])]),
        );
        assert_eq!(mismatches, [] as [String; 0]);
    }

    #[test]
    fn valores_multiples_se_comparan_unidos() {
        // Misma convención que el preview (tag_editor.rs): join("; ").
        let mismatches = verify_written_fields(
            "/m/a.flac",
            &expected(&[("GENRE", "Rock; Pop")]),
            &actual(&[("GENRE", &["Rock", "Pop"])]),
        );
        assert_eq!(mismatches, [] as [String; 0]);
    }

    #[test]
    fn numeros_con_padding_equivalen() {
        // lofty normaliza los campos numéricos al re-leer ("01" → "1"):
        // la igualdad numérica cuenta como verificación correcta.
        let mismatches = verify_written_fields(
            "/m/a.flac",
            &expected(&[("TRACKNUMBER", "01"), ("DATE", "2015")]),
            &actual(&[("TRACKNUMBER", &["1"]), ("DATE", &["2015"])]),
        );
        assert_eq!(mismatches, [] as [String; 0]);
    }

    #[test]
    fn numeros_distintos_son_mismatch() {
        let mismatches = verify_written_fields(
            "/m/a.flac",
            &expected(&[("TRACKNUMBER", "01")]),
            &actual(&[("TRACKNUMBER", &["2"])]),
        );
        assert_eq!(mismatches.len(), 1);
    }
}
