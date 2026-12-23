use soulcrate_core::{
    ActionApplyReport, ActionPreviewResponse, ActionRunRequest, BatchTagApplyReport,
    BatchTagInspection, BatchTagPatch, BatchTagPreview, ConvertApplyReport, ConvertPreviewResponse,
    ConvertRequest, CoverArtInfo, CoverArtOpReport, DiscogsApplyReport, DiscogsApplyRequest,
    DiscogsRelease, DiscogsSearchQuery, DiscogsSearchResult, MutationPlanCreated, UndoReport,
};
use soulcrate_tagger::build_release_patches;
use std::path::PathBuf;
use tauri::State;
use uuid::Uuid;

use crate::UiState;

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) fn tags_open_dir(
    state: State<'_, UiState>,
    dir: PathBuf,
    recursive: Option<bool>,
) -> Result<BatchTagInspection, String> {
    state
        .tag_editor
        .list_directory_tags(&dir, recursive.unwrap_or(false))
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) fn tags_inspect(
    state: State<'_, UiState>,
    file_paths: Vec<PathBuf>,
) -> Result<BatchTagInspection, String> {
    state
        .tag_editor
        .inspect_files(&file_paths)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_apply_preview(
    state: State<'_, UiState>,
    patch: BatchTagPatch,
) -> Result<BatchTagPreview, String> {
    state
        .tag_editor
        .preview_patch(&patch)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_apply(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<BatchTagApplyReport, String> {
    state
        .tag_editor
        .apply_patch(plan_id, Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_convert_preview(
    state: State<'_, UiState>,
    req: ConvertRequest,
) -> Result<ConvertPreviewResponse, String> {
    state
        .tag_editor
        .preview_convert(&req)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_convert_apply(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<ConvertApplyReport, String> {
    state
        .tag_editor
        .apply_convert(plan_id, Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_actions_preview(
    state: State<'_, UiState>,
    req: ActionRunRequest,
) -> Result<ActionPreviewResponse, String> {
    state
        .tag_editor
        .preview_actions(&req)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_actions_apply(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<ActionApplyReport, String> {
    state
        .tag_editor
        .apply_actions(plan_id, Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_undo(state: State<'_, UiState>) -> Result<UndoReport, String> {
    state
        .tag_editor
        .undo_last(Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) fn tags_cover_inspect(
    state: State<'_, UiState>,
    file_path: PathBuf,
) -> Result<Option<CoverArtInfo>, String> {
    state
        .tag_editor
        .inspect_cover(&file_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_cover_import_plan(
    state: State<'_, UiState>,
    file_paths: Vec<PathBuf>,
    image_path: PathBuf,
) -> Result<MutationPlanCreated, String> {
    state
        .tag_editor
        .plan_cover_import(&file_paths, &image_path)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_cover_import(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<CoverArtOpReport, String> {
    state
        .tag_editor
        .apply_cover_plan(plan_id, Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_cover_export_plan(
    state: State<'_, UiState>,
    file_paths: Vec<PathBuf>,
    file_name: Option<String>,
) -> Result<MutationPlanCreated, String> {
    let name = file_name.as_deref().unwrap_or("Cover.jpg");
    state
        .tag_editor
        .plan_cover_export(&file_paths, name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_cover_export(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<CoverArtOpReport, String> {
    state
        .tag_editor
        .apply_cover_plan(plan_id, Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_cover_remove_plan(
    state: State<'_, UiState>,
    file_paths: Vec<PathBuf>,
) -> Result<MutationPlanCreated, String> {
    state
        .tag_editor
        .plan_cover_remove(&file_paths)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_cover_remove(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<CoverArtOpReport, String> {
    state
        .tag_editor
        .apply_cover_plan(plan_id, Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_discogs_search(
    state: State<'_, UiState>,
    query: DiscogsSearchQuery,
) -> Result<Vec<DiscogsSearchResult>, String> {
    state
        .discogs
        .search_releases(&query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_discogs_release(
    state: State<'_, UiState>,
    release_id: u64,
) -> Result<DiscogsRelease, String> {
    state
        .discogs
        .get_release(release_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_discogs_plan(
    state: State<'_, UiState>,
    req: DiscogsApplyRequest,
) -> Result<MutationPlanCreated, String> {
    let rel = state
        .discogs
        .get_release(req.release_id)
        .await
        .map_err(|e| e.to_string())?;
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
    state
        .tag_editor
        .plan_per_file_patches("discogs_apply", &description, &patches, cover_ref)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn tags_discogs_apply(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<DiscogsApplyReport, String> {
    state
        .tag_editor
        .apply_per_file_plan(plan_id, Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}
