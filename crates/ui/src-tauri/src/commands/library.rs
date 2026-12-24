use chrono::Utc;
use soulcrate_core::{
    AlbumPage, AlbumQuery, AlbumWithTracks, ArtistPage, ArtistQuery, AutoTagApplyReport,
    AutoTagApplyRequest, AutoTagPreviewRequest, AutoTagPreviewResponse, BackupPruneReport,
    CoreError, LibraryDashboard, LibraryFacets, LibraryHealthReport, LibraryRepository,
    LibraryRoot, LibrarySafetyState, MutationPlanCreated, MutationPlanDetail, MutationPlanFilter,
    MutationPlanPage, MutationUndoReport, ReorganizeApplyReport, ReorganizePreview,
    ReorganizeRequest, ReorganizeUndoReport, ReviewQueueItem, SearchHit,
    SetLibraryWriteModeRequest, TrackPage, TrackQuery, normalize_library_root,
};
use std::path::PathBuf;
use tauri::State;
use uuid::Uuid;

use crate::{GenreCount, UiState};

#[tauri::command]
pub(crate) async fn search_library(
    state: State<'_, UiState>,
    query: String,
) -> Result<Vec<SearchHit>, String> {
    state
        .db
        .search_fts(&query, 100, 0)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn list_pending_reviews(
    state: State<'_, UiState>,
) -> Result<Vec<ReviewQueueItem>, String> {
    state
        .db
        .list_pending_reviews()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn list_albums(
    state: State<'_, UiState>,
    query: AlbumQuery,
) -> Result<AlbumPage, String> {
    state
        .db
        .list_albums_page(&query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn list_artists(
    state: State<'_, UiState>,
    query: ArtistQuery,
) -> Result<ArtistPage, String> {
    state
        .db
        .list_artists_page(&query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn fetch_album_cover(
    state: State<'_, UiState>,
    album_id: Uuid,
    force: Option<bool>,
) -> Result<bool, String> {
    crate::covers::fetch_and_cache_album_cover(
        &state.db,
        &state.cover_cache,
        album_id,
        force.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub(crate) async fn fetch_artist_photo(
    state: State<'_, UiState>,
    artist_name: String,
    force: Option<bool>,
) -> Result<bool, String> {
    crate::covers::fetch_and_cache_artist_photo(
        &state.cover_cache,
        &artist_name,
        force.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub(crate) async fn list_tracks(
    state: State<'_, UiState>,
    query: TrackQuery,
) -> Result<TrackPage, String> {
    state
        .db
        .list_tracks_page(&query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn list_facets(state: State<'_, UiState>) -> Result<LibraryFacets, String> {
    state.db.list_facets().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn library_health(
    state: State<'_, UiState>,
) -> Result<LibraryHealthReport, String> {
    state
        .db
        .library_health_report()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn library_dashboard(
    state: State<'_, UiState>,
) -> Result<LibraryDashboard, String> {
    state
        .db
        .library_dashboard()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn library_safety(
    state: State<'_, UiState>,
) -> Result<LibrarySafetyState, String> {
    state
        .mutations
        .safety_state()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn set_library_write_mode(
    state: State<'_, UiState>,
    req: SetLibraryWriteModeRequest,
) -> Result<LibrarySafetyState, String> {
    state
        .mutations
        .set_write_mode(req.write_mode)
        .await
        .map_err(|e| e.to_string())?;
    state
        .mutations
        .safety_state()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn set_backup_retention(
    state: State<'_, UiState>,
    retention_days: u32,
) -> Result<LibrarySafetyState, String> {
    state
        .mutations
        .set_backup_retention_days(retention_days)
        .await
        .map_err(|e| e.to_string())?;
    state
        .mutations
        .safety_state()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn prune_backup_copies(
    state: State<'_, UiState>,
) -> Result<BackupPruneReport, String> {
    let days = state
        .mutations
        .backup_retention_days()
        .await
        .map_err(|e| e.to_string())?;
    state
        .mutations
        .prune_backups(days)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn list_mutation_plans(
    state: State<'_, UiState>,
    filter: MutationPlanFilter,
) -> Result<MutationPlanPage, String> {
    state
        .mutations
        .list_plans_page(&filter)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn get_mutation_plan_detail(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<MutationPlanDetail, String> {
    state
        .mutations
        .plan_detail(plan_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn undo_mutation_plan(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<MutationUndoReport, String> {
    let (plan, _) = state
        .mutations
        .get_plan(plan_id)
        .await
        .map_err(|e| e.to_string())?;
    if plan.kind == "reorganize" {
        let report = state
            .reorganizer
            .undo_plan(plan_id)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(MutationUndoReport {
            plan_id: Some(plan_id),
            restored_files: report.restored_files,
            moved_back_files: 0,
            removed_files: 0,
            reindexed_dirs: 0,
            errors: report.errors,
        });
    }
    state
        .mutations
        .undo_plan(plan_id, Some(state.scanner.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn reorganize_preview(
    state: State<'_, UiState>,
    req: ReorganizeRequest,
) -> Result<ReorganizePreview, String> {
    state
        .reorganizer
        .preview(&req)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn reorganize_apply(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<ReorganizeApplyReport, String> {
    state
        .reorganizer
        .apply_plan(plan_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn reorganize_undo(
    state: State<'_, UiState>,
) -> Result<ReorganizeUndoReport, String> {
    state
        .reorganizer
        .undo_last()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn autotag_preview(
    state: State<'_, UiState>,
    req: AutoTagPreviewRequest,
) -> Result<AutoTagPreviewResponse, String> {
    state
        .tagger
        .preview_library(req.album_ids.as_deref(), req.limit.unwrap_or(20))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn autotag_plan(
    state: State<'_, UiState>,
    req: AutoTagApplyRequest,
) -> Result<MutationPlanCreated, String> {
    state
        .tagger
        .plan_library(
            &req.assignments,
            req.embed_cover,
            req.use_style_as_genre,
            state.tag_editor.as_ref(),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn autotag_apply(
    state: State<'_, UiState>,
    plan_id: Uuid,
) -> Result<AutoTagApplyReport, String> {
    state
        .tagger
        .apply_library_plan(plan_id, state.tag_editor.as_ref(), state.scanner.as_ref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn list_genres(state: State<'_, UiState>) -> Result<Vec<GenreCount>, String> {
    let rows = state.db.list_genres().await.map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(name, count)| GenreCount { name, count })
        .collect())
}

#[tauri::command]
pub(crate) async fn scan_library(
    state: State<'_, UiState>,
    root: PathBuf,
) -> Result<usize, String> {
    state
        .scanner
        .scan_directory(&root)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn list_library_roots(
    state: State<'_, UiState>,
) -> Result<Vec<LibraryRoot>, String> {
    state
        .db
        .list_library_roots()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn add_library_root(
    state: State<'_, UiState>,
    root_path: String,
    label: Option<String>,
) -> Result<LibraryRoot, String> {
    let root_path = normalize_library_root(std::path::Path::new(&root_path));
    if root_path.trim().is_empty() {
        return Err(CoreError::InvalidInput("root_path cannot be empty".to_string()).to_string());
    }
    let now = Utc::now();
    let root = LibraryRoot {
        root_path,
        label,
        scan_enabled: true,
        write_enabled: false,
        last_scanned_at: None,
        created_at: now,
        updated_at: now,
    };
    state
        .db
        .upsert_library_root(&root)
        .await
        .map_err(|e| e.to_string())?;
    Ok(root)
}

#[tauri::command]
pub(crate) async fn set_library_root_write(
    state: State<'_, UiState>,
    root_path: String,
    write_enabled: bool,
) -> Result<LibraryRoot, String> {
    let normalized = normalize_library_root(std::path::Path::new(&root_path));
    state
        .db
        .set_library_root_write_enabled(&normalized, write_enabled)
        .await
        .map_err(|e| e.to_string())?;
    state
        .db
        .list_library_roots()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|root| root.root_path == normalized)
        .ok_or_else(|| format!("library root not found: {normalized}"))
}

#[tauri::command]
pub(crate) async fn remove_library_root(
    state: State<'_, UiState>,
    root_path: String,
) -> Result<(), String> {
    let root_path = normalize_library_root(std::path::Path::new(&root_path));
    state
        .db
        .delete_library_root(&root_path)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn resolve_review(
    state: State<'_, UiState>,
    review_id: Uuid,
    status: String,
    selected_release_id: Option<i64>,
) -> Result<(), String> {
    state
        .pipeline
        .resolve_review(review_id, &status, selected_release_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn get_album(
    state: State<'_, UiState>,
    album_id: Uuid,
) -> Result<AlbumWithTracks, String> {
    state
        .db
        .get_album(album_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("album {album_id} not found"))
}
