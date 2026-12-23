use crate::fs_ops::compute_xxh3_file;
use soulcrate_core::{
    CoreError, CoreResult, MetadataStore, MutationFileRecord, MutationOperations, PlannedEdit,
};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use uuid::Uuid;

pub(super) fn cleanup_staged_payload(backup_root: &Path, payload_json: &str) {
    let Ok(ops) = serde_json::from_str::<MutationOperations>(payload_json) else {
        return;
    };
    let staging = backup_root.join("staging");
    for edit in ops.edits {
        if let Some(cover) = edit.cover_file {
            let path = PathBuf::from(cover);
            if path.starts_with(&staging) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

pub(super) fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                dir_size(&path)
            } else {
                entry.metadata().map_or(0, |meta| meta.len())
            }
        })
        .sum()
}

/// Canonicalizes the deepest existing ancestor of `path` and reattaches the
/// remaining components. This prevents symlink escapes while still supporting
/// destinations whose parent directories do not exist yet.
pub(super) fn canonical_scope_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    let mut suffix = Vec::new();
    let mut cursor = path;
    while let Some(parent) = cursor.parent() {
        if let Some(name) = cursor.file_name() {
            suffix.push(name.to_os_string());
        }
        if let Ok(canonical_parent) = std::fs::canonicalize(parent) {
            let mut result = canonical_parent;
            for part in suffix.iter().rev() {
                result.push(part);
            }
            return result;
        }
        cursor = parent;
    }
    path.to_path_buf()
}

pub(super) fn file_stat(path: &Path) -> CoreResult<Option<(i64, i64)>> {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let size = i64::try_from(meta.len()).unwrap_or(i64::MAX);
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX));
            Ok(Some((size, mtime_ns)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(CoreError::Io(e)),
    }
}

pub(super) fn validate_plan_files(
    ops: &MutationOperations,
    files: &[MutationFileRecord],
) -> CoreResult<()> {
    let mut destinations = HashSet::new();
    for file in files {
        match file.action.as_str() {
            "edit" | "move" => {
                let path = Path::new(&file.path);
                let stat = file_stat(path)?.ok_or_else(|| {
                    CoreError::PolicyViolation(format!(
                        "el archivo ya no existe: {}",
                        path.display()
                    ))
                })?;
                if file.before_size != Some(stat.0) || file.before_mtime_ns != Some(stat.1) {
                    return Err(CoreError::PolicyViolation(format!(
                        "el archivo cambió desde la vista previa: {}",
                        path.display()
                    )));
                }
                if file.action == "move" {
                    let to = file
                        .after_path
                        .clone()
                        .ok_or_else(|| CoreError::Internal("move sin destino".to_string()))?;
                    if Path::new(&to).exists() {
                        return Err(CoreError::PolicyViolation(format!(
                            "el destino ya existe: {to}"
                        )));
                    }
                    if !destinations.insert(to) {
                        return Err(CoreError::InvalidInput(
                            "destino duplicado en el plan".to_string(),
                        ));
                    }
                }
            }
            "create" => {
                let path = Path::new(&file.path);
                let current = file_stat(path)?;
                match (file.before_size, current) {
                    (None, None) => {}
                    (Some(size), Some(stat))
                        if size == stat.0 && file.before_mtime_ns == Some(stat.1) => {}
                    (None, Some(_)) => {
                        return Err(CoreError::PolicyViolation(format!(
                            "el destino apareció desde la vista previa: {}",
                            path.display()
                        )));
                    }
                    _ => {
                        return Err(CoreError::PolicyViolation(format!(
                            "el archivo cambió desde la vista previa: {}",
                            path.display()
                        )));
                    }
                }
                if !destinations.insert(file.path.clone()) {
                    return Err(CoreError::InvalidInput(
                        "destino duplicado en el plan".to_string(),
                    ));
                }
            }
            _ => {}
        }
    }
    let _ = ops;
    Ok(())
}

pub(super) fn touched_dirs(ops: &MutationOperations) -> BTreeSet<PathBuf> {
    let mut dirs = BTreeSet::new();
    for edit in &ops.edits {
        if let Some(parent) = Path::new(&edit.path).parent() {
            dirs.insert(parent.to_path_buf());
        }
    }
    for mv in &ops.moves {
        for path in [&mv.from, &mv.to] {
            if let Some(parent) = Path::new(path).parent() {
                dirs.insert(parent.to_path_buf());
            }
        }
    }
    for create in &ops.creates {
        if let Some(parent) = Path::new(&create.path).parent() {
            dirs.insert(parent.to_path_buf());
        }
    }
    dirs
}

pub(super) async fn write_file_atomic(source: &Path, dest: &Path) -> CoreResult<String> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let file_name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dest.with_file_name(format!(".{file_name}.soulcrate-tmp-{}", Uuid::new_v4()));
    if let Err(e) = tokio::fs::copy(source, &tmp).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(CoreError::Io(e));
    }
    let sync_result = std::fs::OpenOptions::new()
        .write(true)
        .open(&tmp)
        .and_then(|file| file.sync_all());
    if let Err(e) = sync_result {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(CoreError::Io(e));
    }
    let hash = compute_xxh3_file(&tmp).await?;
    if let Err(e) = tokio::fs::rename(&tmp, dest).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(CoreError::Io(e));
    }
    Ok(hash)
}

pub(super) async fn restore_backup_atomic(backup: &Path, dest: &Path) -> CoreResult<()> {
    write_file_atomic(backup, dest).await?;
    if let Ok(meta) = std::fs::metadata(backup) {
        let _ = std::fs::set_permissions(dest, meta.permissions());
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
pub(super) fn apply_edit_atomic(
    metadata: &dyn MetadataStore,
    edit: &PlannedEdit,
    plan_id: Uuid,
    index: usize,
) -> CoreResult<()> {
    let path = PathBuf::from(&edit.path);
    let parent = path.parent().ok_or_else(|| {
        CoreError::InvalidInput(format!("path sin directorio: {}", path.display()))
    })?;
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("track");
    let tmp = parent.join(format!(".soulcrate-{plan_id}-{index}-{file_name}"));
    let perms = std::fs::metadata(&path)?.permissions();
    if let Err(e) = std::fs::copy(&path, &tmp) {
        return Err(CoreError::Io(e));
    }

    let result: CoreResult<()> = (|| {
        if !edit.set_fields.is_empty() || !edit.remove_fields.is_empty() {
            metadata.apply_tag_patch(&tmp, &edit.set_fields, &edit.remove_fields)?;
        }
        if let Some(cover_file) = &edit.cover_file {
            let bytes = std::fs::read(cover_file)?;
            let mime = edit.cover_mime.as_deref().unwrap_or("image/jpeg");
            metadata.embed_cover_art(&tmp, &bytes, mime)?;
        }
        if edit.remove_cover {
            metadata.remove_cover_art(&tmp)?;
        }
        let _valid = metadata.read_track_metadata(&tmp)?;
        if edit.cover_file.is_some() && metadata.read_cover_art(&tmp)?.is_none() {
            return Err(CoreError::Integrity(format!(
                "la carátula no se incrustó correctamente en {}",
                path.display()
            )));
        }
        if edit.remove_cover && metadata.read_cover_art(&tmp)?.is_some() {
            return Err(CoreError::Integrity(format!(
                "la carátula no se eliminó correctamente en {}",
                path.display()
            )));
        }
        Ok(())
    })();

    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::set_permissions(&tmp, perms) {
        let _ = std::fs::remove_file(&tmp);
        return Err(CoreError::Io(e));
    }
    if let Err(e) = std::fs::OpenOptions::new()
        .write(true)
        .open(&tmp)
        .and_then(|file| file.sync_all())
    {
        let _ = std::fs::remove_file(&tmp);
        return Err(CoreError::Io(e));
    }
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(CoreError::Io(e));
    }
    Ok(())
}
