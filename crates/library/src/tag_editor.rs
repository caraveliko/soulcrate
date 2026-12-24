use crate::actions::preview_actions as eval_actions_preview;
use crate::format_expr::{evaluate_format, match_filename_pattern};
use crate::mutations::{MutationApplyOutcome, MutationManager};
use crate::scanner::LibraryScanner;
use crate::template::sanitize_path_component;
use soulcrate_core::{
    ActionApplyReport, ActionPreviewResponse, ActionRunRequest, AudioFormat, BatchTagApplyReport,
    BatchTagInspection, BatchTagPatch, BatchTagPreview, BatchTagPreviewItem, ConvertApplyReport,
    ConvertMode, ConvertPreviewItem, ConvertPreviewResponse, ConvertRequest, CoreError, CoreResult,
    CoverArtInfo, CoverArtOpReport, DiscogsApplyReport, MetadataStore, MutationOperations,
    MutationPlanCreated, PlannedCreate, PlannedEdit, PlannedMove, TagDiff, TagFieldSummary,
    TrackTagRecord, UndoReport,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;
use walkdir::{DirEntry, WalkDir};

const STANDARD_PANEL_KEYS: &[&str] = &[
    "TITLE",
    "ARTIST",
    "ALBUMARTIST",
    "ALBUM",
    "DATE",
    "TRACKNUMBER",
    "DISCNUMBER",
    "GENRE",
    "Style",
    "LABEL",
    "CATALOGNUMBER",
    "COUNTRY",
    "DISCOGS_RELEASE_ID",
    "DISCOGS_FORMAT",
];

/// Mp3tag-style multi-file tag inspection, batch patching, actions, cover art,
/// and plan-based mutation execution.
pub struct TagEditorService {
    metadata: Arc<dyn MetadataStore>,
    mutations: Arc<MutationManager>,
}

impl TagEditorService {
    #[must_use]
    pub fn new(metadata: Arc<dyn MetadataStore>, mutations: Arc<MutationManager>) -> Self {
        Self {
            metadata,
            mutations,
        }
    }

    #[must_use]
    pub fn mutations(&self) -> &Arc<MutationManager> {
        &self.mutations
    }

    fn is_allowed_entry(entry: &DirEntry) -> bool {
        if entry.depth() == 0 {
            return true;
        }
        if entry.file_type().is_dir() {
            let name = entry.file_name().to_string_lossy();
            if name.starts_with('.') || name.eq_ignore_ascii_case("playlists") {
                return false;
            }
        }
        true
    }

    /// Reads metadata and extended tags for an explicit list of audio file paths.
    pub fn inspect_files(&self, file_paths: &[PathBuf]) -> CoreResult<BatchTagInspection> {
        let mut files = Vec::with_capacity(file_paths.len());
        for path in file_paths {
            if !path.is_file() {
                continue;
            }
            let metadata = self.metadata.read_track_metadata(path)?;
            let extended_tags = self.metadata.read_extended_tags(path)?;
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            files.push(TrackTagRecord {
                file_path: path.clone(),
                file_name,
                metadata,
                extended_tags,
            });
        }
        let common_fields = Self::summarize_common_fields(&files);
        Ok(BatchTagInspection {
            files,
            common_fields,
        })
    }

    /// Lists audio files in a directory (optionally recursive) and summarizes their tags.
    pub fn list_directory_tags(
        &self,
        dir: &Path,
        recursive: bool,
    ) -> CoreResult<BatchTagInspection> {
        if !dir.is_dir() {
            return Err(CoreError::InvalidInput(format!(
                "directory does not exist: {}",
                dir.display()
            )));
        }

        let max_depth = if recursive { usize::MAX } else { 1 };
        let mut paths = Vec::new();

        for entry in WalkDir::new(dir)
            .max_depth(max_depth)
            .follow_links(false)
            .into_iter()
            .filter_entry(Self::is_allowed_entry)
            .flatten()
        {
            let path = entry.path();
            if path.is_file()
                && let Some(ext) = path.extension().and_then(|e| e.to_str())
                && AudioFormat::from_extension(ext).is_some()
            {
                paths.push(path.to_path_buf());
            }
        }

        paths.sort();
        self.inspect_files(&paths)
    }

    /// Computes `<empty>`, `<same>`, or `<varies>` summary for every field across `files`.
    #[must_use]
    pub fn summarize_common_fields(files: &[TrackTagRecord]) -> BTreeMap<String, TagFieldSummary> {
        let mut all_keys: BTreeSet<String> = STANDARD_PANEL_KEYS
            .iter()
            .map(|k| (*k).to_string())
            .collect();

        for rec in files {
            for key in rec.extended_tags.keys() {
                all_keys.insert(key.clone());
            }
        }

        let mut summary = BTreeMap::new();
        if files.is_empty() {
            for key in all_keys {
                summary.insert(key, TagFieldSummary::Empty);
            }
            return summary;
        }

        for key in all_keys {
            let mut first_val: Option<String> = None;
            let mut all_empty = true;
            let mut varies = false;

            for rec in files {
                let val = rec
                    .extended_tags
                    .get(&key)
                    .map(|v| v.join("; "))
                    .unwrap_or_default();
                let trimmed = val.trim();
                if trimmed.is_empty() {
                    if first_val.is_some() {
                        varies = true;
                        break;
                    }
                } else {
                    all_empty = false;
                    match &first_val {
                        None => {
                            // If a previous file had empty value, it varies
                            if rec.file_path != files[0].file_path {
                                varies = true;
                                break;
                            }
                            first_val = Some(trimmed.to_string());
                        }
                        Some(prev) if prev != trimmed => {
                            varies = true;
                            break;
                        }
                        Some(_) => {}
                    }
                }
            }

            let state = if all_empty {
                TagFieldSummary::Empty
            } else if varies {
                TagFieldSummary::Varies
            } else if let Some(value) = first_val {
                TagFieldSummary::Same { value }
            } else {
                TagFieldSummary::Empty
            };
            summary.insert(key, state);
        }

        summary
    }

    /// Builds a dry-run diff and stores an immutable mutation plan (no writes).
    pub async fn preview_patch(&self, patch: &BatchTagPatch) -> CoreResult<BatchTagPreview> {
        let inspection = self.inspect_files(&patch.file_paths)?;
        let records: BTreeMap<String, &TrackTagRecord> = inspection
            .files
            .iter()
            .map(|rec| (rec.file_path.to_string_lossy().into_owned(), rec))
            .collect();
        let mut items = Vec::new();
        let mut ops = MutationOperations::default();
        for path in &patch.file_paths {
            let path_str = path.to_string_lossy().into_owned();
            if !path.is_file() {
                items.push(BatchTagPreviewItem {
                    file_path: path_str,
                    changes: Vec::new(),
                    warning: Some("file not found".to_string()),
                });
                ops.skipped_files += 1;
                continue;
            }
            let mut changes = Vec::new();
            if let Some(rec) = records.get(&path_str) {
                for (field, value) in &patch.set_fields {
                    let before = rec.extended_tags.get(field).map(|v| v.join("; "));
                    if before.as_deref() != Some(value.as_str()) {
                        changes.push(TagDiff {
                            field: field.clone(),
                            before,
                            after: Some(value.clone()),
                        });
                    }
                }
                for field in &patch.remove_fields {
                    if let Some(values) = rec.extended_tags.get(field) {
                        changes.push(TagDiff {
                            field: field.clone(),
                            before: Some(values.join("; ")),
                            after: None,
                        });
                    }
                }
            }
            items.push(BatchTagPreviewItem {
                file_path: path_str.clone(),
                changes,
                warning: None,
            });
            if !patch.set_fields.is_empty() || !patch.remove_fields.is_empty() {
                ops.edits.push(PlannedEdit {
                    path: path_str,
                    set_fields: patch.set_fields.clone(),
                    remove_fields: patch.remove_fields.clone(),
                    cover_file: None,
                    cover_mime: None,
                    remove_cover: false,
                });
            }
        }
        let description = format!("Editar etiquetas en {} archivo(s)", ops.edits.len());
        let plan = self
            .mutations
            .create_plan("tag_patch", &description, ops)
            .await?;
        let file_count = i64::try_from(items.len()).unwrap_or(0);
        Ok(BatchTagPreview {
            plan_id: plan.id,
            file_count,
            items,
        })
    }

    /// Applies a previously previewed tag patch plan.
    pub async fn apply_patch(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<BatchTagApplyReport> {
        let outcome = self.mutations.apply_plan(plan_id, scanner).await?;
        Ok(BatchTagApplyReport {
            plan_id,
            updated_files: outcome.applied_edits,
            reindexed_dirs: outcome.reindexed_dirs,
            errors: outcome.errors,
        })
    }

    /// Creates a mutation plan from already-resolved per-file patch maps and an
    /// optional cover image.
    pub async fn plan_per_file_patches(
        &self,
        kind: &str,
        description: &str,
        patches: &[(PathBuf, BTreeMap<String, String>)],
        cover: Option<(&[u8], &str)>,
    ) -> CoreResult<MutationPlanCreated> {
        let staged_cover = match cover {
            Some((bytes, mime)) => {
                let ext = mime.rsplit('/').next().unwrap_or("jpg");
                Some((
                    self.mutations
                        .stage_bytes(bytes, ext)?
                        .to_string_lossy()
                        .into_owned(),
                    mime.to_string(),
                ))
            }
            None => None,
        };
        let mut edits = Vec::new();
        let mut skipped_files = 0usize;
        for (path, fields) in patches {
            if !path.is_file() {
                skipped_files += 1;
                continue;
            }
            edits.push(PlannedEdit {
                path: path.to_string_lossy().into_owned(),
                set_fields: fields.clone(),
                remove_fields: Vec::new(),
                cover_file: staged_cover.as_ref().map(|(p, _)| p.clone()),
                cover_mime: staged_cover.as_ref().map(|(_, m)| m.clone()),
                remove_cover: false,
            });
        }
        self.create_edits_plan(kind, description, edits, skipped_files, String::new())
            .await
    }

    pub async fn create_edits_plan(
        &self,
        kind: &str,
        description: &str,
        edits: Vec<PlannedEdit>,
        skipped_files: usize,
        context_json: String,
    ) -> CoreResult<MutationPlanCreated> {
        let file_count = i64::try_from(edits.len()).unwrap_or(0);
        let ops = MutationOperations {
            edits,
            skipped_files,
            context_json,
            ..Default::default()
        };
        let plan = self.mutations.create_plan(kind, description, ops).await?;
        Ok(MutationPlanCreated {
            plan_id: plan.id,
            kind: plan.kind.clone(),
            file_count,
            description: description.to_string(),
        })
    }

    fn build_destination_path(
        evaluated: &str,
        src_path: &Path,
        base_dir: Option<&Path>,
    ) -> CoreResult<PathBuf> {
        let normalized = evaluated.trim().replace('\\', "/");
        let segments: Vec<String> = normalized
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_path_component)
            .collect();

        if segments.is_empty() {
            return Err(CoreError::InvalidInput(
                "evaluated filename pattern produced an empty path".to_string(),
            ));
        }

        let root = if let Some(b) = base_dir {
            b.to_path_buf()
        } else {
            src_path
                .parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        };

        let mut dst = root;
        for seg in &segments[..segments.len() - 1] {
            dst.push(seg);
        }

        let last_seg = &segments[segments.len() - 1];
        let ext = src_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        let file_name = if ext.is_empty()
            || last_seg
                .to_ascii_lowercase()
                .ends_with(&format!(".{}", ext.to_ascii_lowercase()))
        {
            last_seg.clone()
        } else {
            format!("{last_seg}.{ext}")
        };
        dst.push(file_name);

        Ok(dst)
    }

    fn preview_convert_items(&self, req: &ConvertRequest) -> CoreResult<Vec<ConvertPreviewItem>> {
        if req.pattern.trim().is_empty() {
            return Err(CoreError::InvalidInput(
                "converter pattern cannot be empty".to_string(),
            ));
        }
        if req.mode == ConvertMode::TagToTag
            && req
                .target_field
                .as_deref()
                .is_none_or(|f| f.trim().is_empty())
        {
            return Err(CoreError::InvalidInput(
                "target_field is required for tag_to_tag conversion".to_string(),
            ));
        }

        let inspection = self.inspect_files(&req.file_paths)?;
        let mut items = Vec::with_capacity(inspection.files.len());

        match req.mode {
            ConvertMode::TagToFilename => {
                let mut seen_targets: BTreeMap<PathBuf, usize> = BTreeMap::new();
                for rec in &inspection.files {
                    let evaluated = evaluate_format(&req.pattern, rec)?;
                    let dst = Self::build_destination_path(
                        &evaluated,
                        &rec.file_path,
                        req.base_dir.as_deref(),
                    )?;
                    *seen_targets.entry(dst.clone()).or_insert(0) += 1;
                    items.push(ConvertPreviewItem {
                        file_path: rec.file_path.clone(),
                        matched: true,
                        new_path: Some(dst),
                        set_fields: BTreeMap::new(),
                        warning: None,
                    });
                }
                for item in &mut items {
                    if let Some(ref dst) = item.new_path
                        && seen_targets.get(dst).copied().unwrap_or(0) > 1
                    {
                        item.warning = Some("destination path collision".to_string());
                    }
                }
            }
            ConvertMode::FilenameToTag => {
                for rec in &inspection.files {
                    if let Some(fields) = match_filename_pattern(&req.pattern, &rec.file_path)? {
                        let matched = !fields.is_empty();
                        items.push(ConvertPreviewItem {
                            file_path: rec.file_path.clone(),
                            matched,
                            new_path: None,
                            set_fields: fields,
                            warning: if matched {
                                None
                            } else {
                                Some("pattern matched no fields".to_string())
                            },
                        });
                    } else {
                        items.push(ConvertPreviewItem {
                            file_path: rec.file_path.clone(),
                            matched: false,
                            new_path: None,
                            set_fields: BTreeMap::new(),
                            warning: Some("pattern did not match filename".to_string()),
                        });
                    }
                }
            }
            ConvertMode::TagToTag => {
                let target = req
                    .target_field
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or_default()
                    .to_string();
                for rec in &inspection.files {
                    let evaluated = evaluate_format(&req.pattern, rec)?;
                    let mut set_fields = BTreeMap::new();
                    set_fields.insert(target.clone(), evaluated);
                    items.push(ConvertPreviewItem {
                        file_path: rec.file_path.clone(),
                        matched: true,
                        new_path: None,
                        set_fields,
                        warning: None,
                    });
                }
            }
        }

        Ok(items)
    }

    /// Generates a dry-run preview for `Tag -> Filename`, `Filename -> Tag`, or
    /// `Tag -> Tag` and stores an immutable mutation plan.
    pub async fn preview_convert(
        &self,
        req: &ConvertRequest,
    ) -> CoreResult<ConvertPreviewResponse> {
        let items = self.preview_convert_items(req)?;
        let mut ops = MutationOperations::default();
        for item in &items {
            if !item.matched || item.warning.is_some() {
                ops.skipped_files += 1;
                continue;
            }
            match req.mode {
                ConvertMode::TagToFilename => {
                    let Some(new_path) = &item.new_path else {
                        ops.skipped_files += 1;
                        continue;
                    };
                    if new_path == &item.file_path {
                        ops.skipped_files += 1;
                        continue;
                    }
                    ops.moves.push(PlannedMove {
                        from: item.file_path.to_string_lossy().into_owned(),
                        to: new_path.to_string_lossy().into_owned(),
                    });
                }
                ConvertMode::FilenameToTag | ConvertMode::TagToTag => {
                    if item.set_fields.is_empty() {
                        ops.skipped_files += 1;
                        continue;
                    }
                    ops.edits.push(PlannedEdit {
                        path: item.file_path.to_string_lossy().into_owned(),
                        set_fields: item.set_fields.clone(),
                        remove_fields: Vec::new(),
                        cover_file: None,
                        cover_mime: None,
                        remove_cover: false,
                    });
                }
            }
        }
        let description = format!(
            "Conversión de etiquetas/nombres ({} archivo(s))",
            ops.edits.len() + ops.moves.len()
        );
        let plan = self
            .mutations
            .create_plan("tag_convert", &description, ops)
            .await?;
        Ok(ConvertPreviewResponse {
            plan_id: plan.id,
            mode: req.mode,
            items,
        })
    }

    /// Applies a previously previewed conversion plan.
    pub async fn apply_convert(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<ConvertApplyReport> {
        let outcome = self.mutations.apply_plan(plan_id, scanner).await?;
        Ok(ConvertApplyReport {
            applied_files: outcome.applied_files(),
            skipped_files: outcome.skipped_files,
            reindexed_dirs: outcome.reindexed_dirs,
            errors: outcome.errors,
        })
    }

    /// Applies a previously previewed per-file patch plan (e.g. Discogs or bulk auto-tagging).
    pub async fn apply_per_file_plan(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<DiscogsApplyReport> {
        let outcome = self.mutations.apply_plan(plan_id, scanner).await?;
        Ok(DiscogsApplyReport {
            applied_files: outcome.applied_edits,
            embedded_cover: outcome.embedded_cover,
            reindexed_dirs: outcome.reindexed_dirs,
            errors: outcome.errors,
        })
    }

    /// Evaluates a sequence of `TagAction`s, returns a per-file diff preview
    /// and stores an immutable mutation plan.
    pub async fn preview_actions(
        &self,
        req: &ActionRunRequest,
    ) -> CoreResult<ActionPreviewResponse> {
        let inspection = self.inspect_files(&req.file_paths)?;
        let mut response = eval_actions_preview(&inspection.files, &req.actions)?;
        let mut ops = MutationOperations::default();
        for item in &response.items {
            if item.set_fields.is_empty() && item.remove_fields.is_empty() {
                ops.skipped_files += 1;
                continue;
            }
            ops.edits.push(PlannedEdit {
                path: item.file_path.to_string_lossy().into_owned(),
                set_fields: item.set_fields.clone(),
                remove_fields: item.remove_fields.clone(),
                cover_file: None,
                cover_mime: None,
                remove_cover: false,
            });
        }
        let description = format!("Aplicar acciones a {} archivo(s)", ops.edits.len());
        let plan = self
            .mutations
            .create_plan("tag_actions", &description, ops)
            .await?;
        response.plan_id = plan.id;
        Ok(response)
    }

    /// Applies a previously previewed actions plan.
    pub async fn apply_actions(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<ActionApplyReport> {
        let outcome = self.mutations.apply_plan(plan_id, scanner).await?;
        Ok(ActionApplyReport {
            applied_files: outcome.applied_edits,
            reindexed_dirs: outcome.reindexed_dirs,
            undo_batch_id: Some(plan_id.to_string()),
            errors: outcome.errors,
        })
    }

    /// Reverts the most recently applied tag/cover plan (persistent across restarts).
    pub async fn undo_last(&self, scanner: Option<&LibraryScanner>) -> CoreResult<UndoReport> {
        let report = self
            .mutations
            .undo_last(None, Some("reorganize"), scanner)
            .await?;
        Ok(UndoReport {
            restored_files: report.restored_files + report.moved_back_files + report.removed_files,
            reindexed_dirs: report.reindexed_dirs,
            errors: report.errors,
        })
    }

    pub async fn undo_plan(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<UndoReport> {
        let report = self.mutations.undo_plan(plan_id, scanner).await?;
        Ok(UndoReport {
            restored_files: report.restored_files + report.moved_back_files + report.removed_files,
            reindexed_dirs: report.reindexed_dirs,
            errors: report.errors,
        })
    }

    /// Reads the embedded front cover art of `path` and returns base64-encoded metadata.
    pub fn inspect_cover(&self, path: &Path) -> CoreResult<Option<CoverArtInfo>> {
        let Some((bytes, mime_type)) = self.metadata.read_cover_art(path)? else {
            return Ok(None);
        };
        let size_bytes = bytes.len();
        let data_base64 = encode_base64(&bytes);
        Ok(Some(CoverArtInfo {
            mime_type,
            pic_type: "CoverFront".to_string(),
            size_bytes,
            data_base64,
        }))
    }

    pub async fn apply_plan(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<MutationApplyOutcome> {
        self.mutations.apply_plan(plan_id, scanner).await
    }

    pub async fn apply_cover_plan(
        &self,
        plan_id: Uuid,
        scanner: Option<&LibraryScanner>,
    ) -> CoreResult<CoverArtOpReport> {
        let outcome = self.mutations.apply_plan(plan_id, scanner).await?;
        Ok(CoverArtOpReport {
            updated_files: outcome.applied_edits + outcome.created_files,
            exported_paths: outcome.exported_paths,
            errors: outcome.errors,
        })
    }

    /// Builds a cover-import mutation plan (embeds image bytes into selected files).
    pub async fn plan_cover_import(
        &self,
        file_paths: &[PathBuf],
        image_path: &Path,
    ) -> CoreResult<MutationPlanCreated> {
        let bytes = std::fs::read(image_path).map_err(|e| {
            CoreError::InvalidInput(format!(
                "failed to read cover {}: {e}",
                image_path.display()
            ))
        })?;
        let ext = image_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mime = match ext.as_str() {
            "png" => "image/png",
            "webp" => "image/webp",
            _ => "image/jpeg",
        };
        let staged = self
            .mutations
            .stage_bytes(&bytes, if ext.is_empty() { "jpg" } else { &ext })?
            .to_string_lossy()
            .into_owned();
        let mut edits = Vec::new();
        let mut skipped_files = 0usize;
        for path in file_paths {
            if !path.is_file() {
                skipped_files += 1;
                continue;
            }
            edits.push(PlannedEdit {
                path: path.to_string_lossy().into_owned(),
                set_fields: BTreeMap::new(),
                remove_fields: Vec::new(),
                cover_file: Some(staged.clone()),
                cover_mime: Some(mime.to_string()),
                remove_cover: false,
            });
        }
        let description = format!("Incrustar carátula en {} archivo(s)", edits.len());
        self.create_edits_plan(
            "cover_import",
            &description,
            edits,
            skipped_files,
            String::new(),
        )
        .await
    }

    /// Builds a plan removing embedded cover art from selected files.
    pub async fn plan_cover_remove(
        &self,
        file_paths: &[PathBuf],
    ) -> CoreResult<MutationPlanCreated> {
        let mut edits = Vec::new();
        let mut skipped_files = 0usize;
        for path in file_paths {
            if !path.is_file() {
                skipped_files += 1;
                continue;
            }
            edits.push(PlannedEdit {
                path: path.to_string_lossy().into_owned(),
                set_fields: BTreeMap::new(),
                remove_fields: Vec::new(),
                cover_file: None,
                cover_mime: None,
                remove_cover: true,
            });
        }
        let description = format!("Eliminar carátula de {} archivo(s)", edits.len());
        self.create_edits_plan(
            "cover_remove",
            &description,
            edits,
            skipped_files,
            String::new(),
        )
        .await
    }

    /// Builds a plan exporting the first embedded cover per album directory.
    pub async fn plan_cover_export(
        &self,
        file_paths: &[PathBuf],
        file_name: &str,
    ) -> CoreResult<MutationPlanCreated> {
        let safe_name = sanitize_path_component(file_name);
        let mut seen_dirs = std::collections::BTreeSet::new();
        let mut creates = Vec::new();
        let mut skipped_files = 0usize;
        for path in file_paths {
            let Some(dir) = path.parent() else {
                continue;
            };
            if !seen_dirs.insert(dir.to_path_buf()) {
                continue;
            }
            match self.metadata.read_cover_art(path)? {
                Some((bytes, _)) => {
                    let staged = self
                        .mutations
                        .stage_bytes(&bytes, "jpg")?
                        .to_string_lossy()
                        .into_owned();
                    creates.push(PlannedCreate {
                        path: dir.join(&safe_name).to_string_lossy().into_owned(),
                        source_file: staged,
                    });
                }
                None => skipped_files += 1,
            }
        }
        let file_count = i64::try_from(creates.len()).unwrap_or(0);
        let ops = MutationOperations {
            creates,
            skipped_files,
            ..Default::default()
        };
        let description = format!("Exportar carátulas ({file_count} archivo(s))");
        let plan = self
            .mutations
            .create_plan("cover_export", &description, ops)
            .await?;
        Ok(MutationPlanCreated {
            plan_id: plan.id,
            kind: plan.kind.clone(),
            file_count,
            description,
        })
    }
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
