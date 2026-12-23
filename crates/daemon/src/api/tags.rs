use axum::extract::{Path, State};
use axum::response::Json;
use serde::Deserialize;

use soulcrate_core::{
    ActionApplyReport, ActionPreviewResponse, ActionRunRequest, ApplyMutationPlanRequest,
    BatchTagApplyReport, BatchTagInspection, BatchTagPatch, BatchTagPreview, ConvertApplyReport,
    ConvertPreviewResponse, ConvertRequest, CoverArtInfo, CoverArtOpReport, DiscogsApplyReport,
    DiscogsApplyRequest, DiscogsRelease, DiscogsSearchQuery, DiscogsSearchResult,
    MutationPlanCreated, UndoReport,
};
use soulcrate_tagger::build_release_patches;
use std::path::PathBuf;

use super::{ApiError, DaemonState};

#[derive(Debug, Deserialize)]
pub struct OpenTagDirRequest {
    pub dir: PathBuf,
    pub recursive: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct InspectTagsRequest {
    pub file_paths: Vec<PathBuf>,
}

#[derive(Debug, Deserialize)]
pub struct CoverInspectRequest {
    pub file_path: PathBuf,
}

#[derive(Debug, Deserialize)]
pub struct CoverImportRequest {
    pub file_paths: Vec<PathBuf>,
    pub image_path: PathBuf,
}

#[derive(Debug, Deserialize)]
pub struct CoverExportRequest {
    pub file_paths: Vec<PathBuf>,
    pub file_name: Option<String>,
}

pub(super) async fn tags_open_dir(
    State(state): State<DaemonState>,
    Json(req): Json<OpenTagDirRequest>,
) -> Result<Json<BatchTagInspection>, ApiError> {
    let recursive = req.recursive.unwrap_or(false);
    let inspection = state.tag_editor.list_directory_tags(&req.dir, recursive)?;
    Ok(Json(inspection))
}

pub(super) async fn tags_inspect(
    State(state): State<DaemonState>,
    Json(req): Json<InspectTagsRequest>,
) -> Result<Json<BatchTagInspection>, ApiError> {
    let inspection = state.tag_editor.inspect_files(&req.file_paths)?;
    Ok(Json(inspection))
}

pub(super) async fn tags_apply_preview(
    State(state): State<DaemonState>,
    Json(patch): Json<BatchTagPatch>,
) -> Result<Json<BatchTagPreview>, ApiError> {
    Ok(Json(state.tag_editor.preview_patch(&patch).await?))
}

pub(super) async fn tags_apply(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<BatchTagApplyReport>, ApiError> {
    let report = state
        .tag_editor
        .apply_patch(req.plan_id, Some(state.scanner.as_ref()))
        .await?;
    Ok(Json(report))
}

pub(super) async fn tags_convert_preview(
    State(state): State<DaemonState>,
    Json(req): Json<ConvertRequest>,
) -> Result<Json<ConvertPreviewResponse>, ApiError> {
    let preview = state.tag_editor.preview_convert(&req).await?;
    Ok(Json(preview))
}

pub(super) async fn tags_convert_apply(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<ConvertApplyReport>, ApiError> {
    let report = state
        .tag_editor
        .apply_convert(req.plan_id, Some(state.scanner.as_ref()))
        .await?;
    Ok(Json(report))
}

pub(super) async fn tags_actions_preview(
    State(state): State<DaemonState>,
    Json(req): Json<ActionRunRequest>,
) -> Result<Json<ActionPreviewResponse>, ApiError> {
    let preview = state.tag_editor.preview_actions(&req).await?;
    Ok(Json(preview))
}

pub(super) async fn tags_actions_apply(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<ActionApplyReport>, ApiError> {
    let report = state
        .tag_editor
        .apply_actions(req.plan_id, Some(state.scanner.as_ref()))
        .await?;
    Ok(Json(report))
}

pub(super) async fn tags_undo(
    State(state): State<DaemonState>,
) -> Result<Json<UndoReport>, ApiError> {
    let report = state
        .tag_editor
        .undo_last(Some(state.scanner.as_ref()))
        .await?;
    Ok(Json(report))
}

pub(super) async fn tags_cover_inspect(
    State(state): State<DaemonState>,
    Json(req): Json<CoverInspectRequest>,
) -> Result<Json<Option<CoverArtInfo>>, ApiError> {
    let info = state.tag_editor.inspect_cover(&req.file_path)?;
    Ok(Json(info))
}

pub(super) async fn tags_cover_import_plan(
    State(state): State<DaemonState>,
    Json(req): Json<CoverImportRequest>,
) -> Result<Json<MutationPlanCreated>, ApiError> {
    let plan = state
        .tag_editor
        .plan_cover_import(&req.file_paths, &req.image_path)
        .await?;
    Ok(Json(plan))
}

pub(super) async fn tags_cover_import(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<CoverArtOpReport>, ApiError> {
    let report = state
        .tag_editor
        .apply_cover_plan(req.plan_id, Some(state.scanner.as_ref()))
        .await?;
    Ok(Json(report))
}

pub(super) async fn tags_cover_export_plan(
    State(state): State<DaemonState>,
    Json(req): Json<CoverExportRequest>,
) -> Result<Json<MutationPlanCreated>, ApiError> {
    let name = req.file_name.as_deref().unwrap_or("Cover.jpg");
    let plan = state
        .tag_editor
        .plan_cover_export(&req.file_paths, name)
        .await?;
    Ok(Json(plan))
}

pub(super) async fn tags_cover_export(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<CoverArtOpReport>, ApiError> {
    let report = state
        .tag_editor
        .apply_cover_plan(req.plan_id, Some(state.scanner.as_ref()))
        .await?;
    Ok(Json(report))
}

pub(super) async fn tags_cover_remove_plan(
    State(state): State<DaemonState>,
    Json(req): Json<InspectTagsRequest>,
) -> Result<Json<MutationPlanCreated>, ApiError> {
    let plan = state.tag_editor.plan_cover_remove(&req.file_paths).await?;
    Ok(Json(plan))
}

pub(super) async fn tags_cover_remove(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<CoverArtOpReport>, ApiError> {
    let report = state
        .tag_editor
        .apply_cover_plan(req.plan_id, Some(state.scanner.as_ref()))
        .await?;
    Ok(Json(report))
}

pub(super) async fn tags_discogs_search(
    State(state): State<DaemonState>,
    Json(query): Json<DiscogsSearchQuery>,
) -> Result<Json<Vec<DiscogsSearchResult>>, ApiError> {
    let results = state.discogs.search_releases(&query).await?;
    Ok(Json(results))
}

pub(super) async fn tags_discogs_release(
    State(state): State<DaemonState>,
    Path(id): Path<u64>,
) -> Result<Json<DiscogsRelease>, ApiError> {
    let rel = state.discogs.get_release(id).await?;
    Ok(Json(rel))
}

pub(super) async fn tags_discogs_plan(
    State(state): State<DaemonState>,
    Json(req): Json<DiscogsApplyRequest>,
) -> Result<Json<MutationPlanCreated>, ApiError> {
    let rel = state.discogs.get_release(req.release_id).await?;
    let cover = if req.embed_cover {
        let url = req.cover_url.as_deref().or(rel.cover_url.as_deref());
        if let Some(u) = url {
            state.discogs.download_cover(u).await.ok()
        } else {
            None
        }
    } else {
        None
    };
    let patches = build_release_patches(&rel, &req.file_paths, req.use_style_as_genre);
    let cover_ref = cover.as_ref().map(|(b, m)| (b.as_slice(), m.as_str()));
    let description = format!(
        "Aplicar Discogs #{} a {} archivo(s)",
        req.release_id,
        req.file_paths.len()
    );
    let plan = state
        .tag_editor
        .plan_per_file_patches("discogs_apply", &description, &patches, cover_ref)
        .await?;
    Ok(Json(plan))
}

pub(super) async fn tags_discogs_apply(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<DiscogsApplyReport>, ApiError> {
    let report = state
        .tag_editor
        .apply_per_file_plan(req.plan_id, Some(state.scanner.as_ref()))
        .await?;
    Ok(Json(report))
}
