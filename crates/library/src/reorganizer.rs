use crate::mutations::MutationManager;
use crate::template::render_track_path;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use soulcrate_core::{
    AlbumWithTracks, CoreError, CoreResult, LibraryRepository, MutationOperations,
    PathTemplateContext, PlannedMove, ReorganizeApplyReport, ReorganizePreview,
    ReorganizePreviewItem, ReorganizeRequest, ReorganizeUndoReport, TagKind,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TrackMoveRecord {
    track_id: Uuid,
    from: String,
    to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AlbumChangeRecord {
    album_id: Uuid,
    old_root: String,
    new_root: String,
    old_cover: Option<String>,
    new_cover: Option<String>,
    track_moves: Vec<TrackMoveRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ReorganizeContext {
    root: String,
    skipped_files: usize,
    conflicts: usize,
    #[serde(default)]
    warnings: Vec<String>,
    album_changes: Vec<AlbumChangeRecord>,
}

/// Reorganizes an already-indexed library using a path template, with a
/// collision-checked dry-run preview, persistent plan, atomic moves and undo.
pub struct LibraryReorganizer {
    repo: Arc<dyn LibraryRepository>,
    mutations: Arc<MutationManager>,
}

impl LibraryReorganizer {
    #[must_use]
    pub fn new(repo: Arc<dyn LibraryRepository>, mutations: Arc<MutationManager>) -> Self {
        Self { repo, mutations }
    }

    fn normalized_root(root: &Path) -> String {
        root.to_string_lossy()
            .trim_end_matches(['/', '\\'])
            .to_string()
    }

    async fn load_albums(&self, req: &ReorganizeRequest) -> CoreResult<Vec<AlbumWithTracks>> {
        let mut out = Vec::new();
        if let Some(ids) = &req.album_ids {
            for id in ids {
                if let Some(full) = self.repo.get_album(*id).await? {
                    out.push(full);
                }
            }
            return Ok(out);
        }
        let root = Self::normalized_root(&req.root);
        let albums = self.repo.list_albums_under_root(&root).await?;
        for album in albums {
            if let Some(full) = self.repo.get_album(album.id).await? {
                out.push(full);
            }
        }
        Ok(out)
    }

    fn album_genre(album: &AlbumWithTracks) -> String {
        album
            .tags
            .iter()
            .find(|t| t.kind == TagKind::Genre)
            .or_else(|| album.tags.iter().find(|t| t.kind == TagKind::Style))
            .map_or_else(|| "Unknown".to_string(), |t| t.name.clone())
    }

    #[allow(clippy::too_many_lines)]
    fn build_preview_and_ops(
        req: &ReorganizeRequest,
        full_albums: &[AlbumWithTracks],
    ) -> CoreResult<(
        Vec<ReorganizePreviewItem>,
        usize,
        usize,
        MutationOperations,
        ReorganizeContext,
    )> {
        let root_norm = PathBuf::from(Self::normalized_root(&req.root));
        let mut items: Vec<ReorganizePreviewItem> = Vec::new();
        let mut destination_counts: HashMap<PathBuf, usize> = HashMap::new();

        for album in full_albums {
            let genre = Self::album_genre(album);
            for track in &album.tracks {
                let current = PathBuf::from(&track.file_path);
                let ext = current
                    .extension()
                    .and_then(|e| e.to_str())
                    .map_or_else(|| track.codec.clone(), str::to_ascii_lowercase);
                let ctx = PathTemplateContext {
                    library_root: req.root.clone(),
                    genre: genre.clone(),
                    album_artist: album.album.album_artist.clone(),
                    artist: track.artist.clone(),
                    year: album.album.year,
                    album: album.album.title.clone(),
                    format: album.album.format.clone(),
                    disc: u32::try_from(track.disc_number).unwrap_or(1),
                    track: u32::try_from(track.track_number).unwrap_or(1),
                    title: track.title.clone(),
                    ext,
                };
                let new_path = render_track_path(&req.path_template, &ctx)?;
                let changed = new_path != current;
                if changed {
                    *destination_counts.entry(new_path.clone()).or_insert(0) += 1;
                }
                items.push(ReorganizePreviewItem {
                    track_id: track.id,
                    album_id: album.album.id,
                    title: track.title.clone(),
                    current_path: current,
                    new_path,
                    changed,
                    warning: None,
                });
            }
        }

        for item in &mut items {
            if !item.changed {
                continue;
            }
            if destination_counts.get(&item.new_path).copied().unwrap_or(0) > 1 {
                item.warning = Some("destination path collision".to_string());
                continue;
            }
            if !item.new_path.starts_with(&root_norm) {
                item.warning = Some("destination is outside library root".to_string());
                continue;
            }
            if item.new_path.exists() && item.new_path != item.current_path {
                item.warning = Some("destination already exists".to_string());
            }
        }

        let changed_files = items.iter().filter(|i| i.changed).count();
        let conflicts = items
            .iter()
            .filter(|i| i.changed && i.warning.is_some())
            .count();

        let mut ops = MutationOperations::default();
        let mut context = ReorganizeContext {
            root: root_norm.to_string_lossy().into_owned(),
            conflicts,
            ..Default::default()
        };
        let mut moved_by_album: HashMap<Uuid, Vec<TrackMoveRecord>> = HashMap::new();
        let mut first_root_by_album: HashMap<Uuid, PathBuf> = HashMap::new();
        let mut skipped_files = 0usize;

        for item in &items {
            if !item.changed || item.warning.is_some() {
                skipped_files += 1;
                continue;
            }
            let from = item.current_path.to_string_lossy().into_owned();
            let to = item.new_path.to_string_lossy().into_owned();
            ops.moves.push(PlannedMove {
                from: from.clone(),
                to: to.clone(),
            });
            moved_by_album
                .entry(item.album_id)
                .or_default()
                .push(TrackMoveRecord {
                    track_id: item.track_id,
                    from,
                    to,
                });
            if let Some(parent) = item.new_path.parent() {
                first_root_by_album
                    .entry(item.album_id)
                    .or_insert_with(|| parent.to_path_buf());
            }
        }
        for (album_id, track_moves) in moved_by_album {
            let Some(original) = full_albums.iter().find(|a| a.album.id == album_id) else {
                continue;
            };
            let Some(new_root) = first_root_by_album.get(&album_id).cloned() else {
                continue;
            };
            let old_root = PathBuf::from(&original.album.root_path);
            let old_cover = original.album.cover_path.clone();
            let mut new_cover = old_cover.clone();
            if let Some(old_cover_str) = &old_cover {
                let old_cover_path = PathBuf::from(old_cover_str);
                if let Some(file_name) = old_cover_path.file_name() {
                    let candidate = new_root.join(file_name);
                    if candidate != old_cover_path && old_cover_path.starts_with(&old_root) {
                        if old_cover_path.exists() {
                            if candidate.exists() {
                                context.warnings.push(format!(
                                    "cover destination exists: {}",
                                    candidate.display()
                                ));
                            } else {
                                ops.moves.push(PlannedMove {
                                    from: old_cover_path.to_string_lossy().into_owned(),
                                    to: candidate.to_string_lossy().into_owned(),
                                });
                                new_cover = Some(candidate.to_string_lossy().into_owned());
                            }
                        } else {
                            new_cover = Some(candidate.to_string_lossy().into_owned());
                        }
                    }
                }
            }
            context.album_changes.push(AlbumChangeRecord {
                album_id,
                old_root: old_root.to_string_lossy().into_owned(),
                new_root: new_root.to_string_lossy().into_owned(),
                old_cover,
                new_cover,
                track_moves,
            });
        }
        context.skipped_files = skipped_files;
        ops.skipped_files = skipped_files;
        let _ = (changed_files, conflicts, skipped_files);
        Ok((items, changed_files, conflicts, ops, context))
    }

    /// Dry-run: renders the target layout without touching disk or database and
    /// stores an immutable reorganization plan.
    pub async fn preview(&self, req: &ReorganizeRequest) -> CoreResult<ReorganizePreview> {
        let full_albums = self.load_albums(req).await?;
        let (items, changed_files, conflicts, mut ops, context) =
            Self::build_preview_and_ops(req, &full_albums)?;
        ops.context_json = serde_json::to_string(&context)
            .map_err(|e| CoreError::Internal(format!("serialize reorganize context: {e}")))?;
        let description = format!("Reorganizar {changed_files} archivo(s)");
        let plan = self
            .mutations
            .create_plan("reorganize", &description, ops)
            .await?;
        Ok(ReorganizePreview {
            plan_id: plan.id,
            items,
            changed_files,
            conflicts,
        })
    }

    fn parse_plan_context(
        payload_json: &str,
    ) -> CoreResult<(MutationOperations, ReorganizeContext)> {
        let ops: MutationOperations = serde_json::from_str(payload_json)
            .map_err(|e| CoreError::Internal(format!("invalid reorganize payload: {e}")))?;
        let context: ReorganizeContext = serde_json::from_str(&ops.context_json)
            .map_err(|e| CoreError::Internal(format!("invalid reorganize context: {e}")))?;
        Ok((ops, context))
    }

    /// Applies a previewed reorganization plan (atomic moves, persistent audit
    /// journal and DB path updates).
    pub async fn apply_plan(&self, plan_id: Uuid) -> CoreResult<ReorganizeApplyReport> {
        let (plan, _) = self.mutations.get_plan(plan_id).await?;
        if plan.kind != "reorganize" {
            return Err(CoreError::InvalidInput(
                "mutation plan is not a reorganize plan".to_string(),
            ));
        }
        let (_ops, context) = Self::parse_plan_context(&plan.payload_json)?;
        let outcome = self.mutations.apply_plan(plan_id, None).await?;
        let mut errors = outcome.errors.clone();
        errors.extend(context.warnings.clone());
        let mut updated_albums = 0usize;

        for change in &context.album_changes {
            let Some(mut current) = self.repo.get_album(change.album_id).await? else {
                continue;
            };
            current.album.root_path.clone_from(&change.new_root);
            current.album.cover_path.clone_from(&change.new_cover);
            current.album.updated_at = Utc::now();
            for track_move in &change.track_moves {
                if let Some(track) = current
                    .tracks
                    .iter_mut()
                    .find(|t| t.id == track_move.track_id)
                {
                    track.file_path.clone_from(&track_move.to);
                    track.updated_at = Utc::now();
                }
            }
            match self
                .repo
                .upsert_album(&current.album, &current.tracks, &current.tags)
                .await
            {
                Ok(()) => updated_albums += 1,
                Err(e) => errors.push(format!("update album {}: {e}", change.album_id)),
            }
            prune_empty_dirs(Path::new(&change.old_root), Path::new(&context.root));
        }

        let moved_files = context
            .album_changes
            .iter()
            .map(|change| change.track_moves.len())
            .sum();
        Ok(ReorganizeApplyReport {
            moved_files,
            skipped_files: context.skipped_files,
            updated_albums,
            conflicts: context.conflicts,
            errors,
        })
    }

    /// Reverts a previously applied reorganization plan (files + DB paths).
    pub async fn undo_plan(&self, plan_id: Uuid) -> CoreResult<ReorganizeUndoReport> {
        let (plan, _) = self.mutations.get_plan(plan_id).await?;
        if plan.kind != "reorganize" {
            return Err(CoreError::InvalidInput(
                "mutation plan is not a reorganize plan".to_string(),
            ));
        }
        let (_ops, context) = Self::parse_plan_context(&plan.payload_json)?;
        let report = self.mutations.undo_plan(plan_id, None).await?;
        let mut errors = report.errors.clone();
        let mut updated_albums = 0usize;

        for change in &context.album_changes {
            let Some(mut current) = self.repo.get_album(change.album_id).await? else {
                continue;
            };
            let mut restored_tracks: HashMap<Uuid, String> = HashMap::new();
            for track_move in &change.track_moves {
                if Path::new(&track_move.from).exists() {
                    restored_tracks.insert(track_move.track_id, track_move.from.clone());
                }
            }
            if !restored_tracks.is_empty() || change.track_moves.is_empty() {
                current.album.root_path.clone_from(&change.old_root);
                current.album.cover_path.clone_from(&change.old_cover);
                current.album.updated_at = Utc::now();
                for track in &mut current.tracks {
                    if let Some(old_path) = restored_tracks.get(&track.id) {
                        track.file_path.clone_from(old_path);
                        track.updated_at = Utc::now();
                    }
                }
                match self
                    .repo
                    .upsert_album(&current.album, &current.tracks, &current.tags)
                    .await
                {
                    Ok(()) => updated_albums += 1,
                    Err(e) => errors.push(format!("restore album {}: {e}", change.album_id)),
                }
            } else if !report.errors.is_empty() {
                errors.push(format!(
                    "album {}: no se pudieron restaurar sus pistas",
                    change.album_id
                ));
            }
            prune_empty_dirs(Path::new(&change.new_root), Path::new(&context.root));
        }

        let restored_files = context
            .album_changes
            .iter()
            .flat_map(|change| &change.track_moves)
            .filter(|track_move| Path::new(&track_move.from).exists())
            .count();
        Ok(ReorganizeUndoReport {
            restored_files,
            updated_albums,
            errors,
        })
    }

    /// Reverts the most recent reorganization plan, even after a restart.
    pub async fn undo_last(&self) -> CoreResult<ReorganizeUndoReport> {
        let Some(plan) = self
            .mutations
            .find_undoable_plan(Some("reorganize"), None)
            .await?
        else {
            return Err(CoreError::NotFound("nothing to undo".to_string()));
        };
        self.undo_plan(plan.id).await
    }
}

fn prune_empty_dirs(start: &Path, stop: &Path) {
    let mut current = start.to_path_buf();
    while current != stop && current.starts_with(stop) {
        let is_empty =
            std::fs::read_dir(&current).is_ok_and(|mut entries| entries.next().is_none());
        if !is_empty || std::fs::remove_dir(&current).is_err() {
            break;
        }
        let Some(parent) = current.parent() else {
            break;
        };
        current = parent.to_path_buf();
    }
}
