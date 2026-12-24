use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::response::{IntoResponse, Json};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use soulcrate_core::{
    AlbumPage, AlbumQuery, AlbumWithTracks, ApplyMutationPlanRequest, AutoTagApplyReport,
    AutoTagApplyRequest, AutoTagPreviewRequest, AutoTagPreviewResponse, BackupPruneReport,
    CoreError, CoreResult, LibraryDashboard, LibraryFacets, LibraryHealthReport, LibraryRepository,
    LibraryRoot, LibrarySafetyState, MetadataStore, MutationPlanCreated, MutationPlanSummary,
    MutationUndoReport, ReorganizeApplyReport, ReorganizePreview, ReorganizeRequest,
    ReorganizeUndoReport, SetBackupRetentionRequest, SetLibraryRootWriteRequest,
    SetLibraryWriteModeRequest, TrackPage, TrackQuery, normalize_library_root,
};
use soulcrate_library::{CoverCache, LoftyMetadataStore};
use std::path::PathBuf;
use uuid::Uuid;

use super::{ApiError, DaemonState};

#[derive(Debug, Deserialize)]
pub struct CoverQuery {
    pub size: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct GenreCount {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Deserialize)]
pub struct ResolveReviewRequest {
    pub status: String,
    pub selected_release_id: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct ScanRequest {
    pub root: PathBuf,
}

#[derive(Debug, Deserialize)]
pub struct LibraryRootRequest {
    pub root_path: PathBuf,
    pub label: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RemoveLibraryRootRequest {
    pub root_path: PathBuf,
}

pub(super) async fn search_library(
    State(state): State<DaemonState>,
    Query(params): Query<SearchQuery>,
) -> Result<Json<Vec<soulcrate_core::SearchHit>>, ApiError> {
    let limit = params.limit.unwrap_or(50).min(200);
    let offset = params.offset.unwrap_or(0);
    let hits = state.db.search_fts(&params.q, limit, offset).await?;
    Ok(Json(hits))
}

pub(super) async fn get_album(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
) -> Result<Json<soulcrate_core::AlbumWithTracks>, ApiError> {
    let album = state
        .db
        .get_album(id)
        .await?
        .ok_or_else(|| CoreError::NotFound(format!("album {id} not found")))?;
    Ok(Json(album))
}

pub(super) async fn scan_library(
    State(state): State<DaemonState>,
    Json(req): Json<ScanRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let indexed = state.scanner.scan_directory(&req.root).await?;
    Ok(Json(serde_json::json!({ "indexed_tracks": indexed })))
}

pub(super) async fn list_reviews(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<soulcrate_core::ReviewQueueItem>>, ApiError> {
    let items = state.db.list_pending_reviews().await?;
    Ok(Json(items))
}

pub(super) async fn list_albums(
    State(state): State<DaemonState>,
    Query(query): Query<AlbumQuery>,
) -> Result<Json<AlbumPage>, ApiError> {
    Ok(Json(state.db.list_albums_page(&query).await?))
}

pub(super) async fn list_tracks(
    State(state): State<DaemonState>,
    Query(query): Query<TrackQuery>,
) -> Result<Json<TrackPage>, ApiError> {
    Ok(Json(state.db.list_tracks_page(&query).await?))
}

pub(super) async fn get_library_facets(
    State(state): State<DaemonState>,
) -> Result<Json<LibraryFacets>, ApiError> {
    Ok(Json(state.db.list_facets().await?))
}

pub(super) async fn get_library_health(
    State(state): State<DaemonState>,
) -> Result<Json<LibraryHealthReport>, ApiError> {
    Ok(Json(state.db.library_health_report().await?))
}

pub(super) async fn get_library_dashboard(
    State(state): State<DaemonState>,
) -> Result<Json<LibraryDashboard>, ApiError> {
    Ok(Json(state.db.library_dashboard().await?))
}

pub(super) async fn get_library_safety(
    State(state): State<DaemonState>,
) -> Result<Json<LibrarySafetyState>, ApiError> {
    Ok(Json(state.mutations.safety_state().await?))
}

pub(super) async fn set_library_write_mode(
    State(state): State<DaemonState>,
    Json(req): Json<SetLibraryWriteModeRequest>,
) -> Result<Json<LibrarySafetyState>, ApiError> {
    state.mutations.set_write_mode(req.write_mode).await?;
    Ok(Json(state.mutations.safety_state().await?))
}

pub(super) async fn list_mutation_plans(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<MutationPlanSummary>>, ApiError> {
    Ok(Json(state.mutations.list_plans(100).await?))
}

pub(super) async fn set_backup_retention(
    State(state): State<DaemonState>,
    Json(req): Json<SetBackupRetentionRequest>,
) -> Result<Json<LibrarySafetyState>, ApiError> {
    state
        .mutations
        .set_backup_retention_days(req.retention_days)
        .await?;
    Ok(Json(state.mutations.safety_state().await?))
}

pub(super) async fn prune_backups(
    State(state): State<DaemonState>,
) -> Result<Json<BackupPruneReport>, ApiError> {
    let days = state.mutations.backup_retention_days().await?;
    Ok(Json(state.mutations.prune_backups(days).await?))
}

pub(super) async fn undo_mutation_plan(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
) -> Result<Json<MutationUndoReport>, ApiError> {
    let (plan, _) = state.mutations.get_plan(id).await?;
    if plan.kind == "reorganize" {
        let report = state.reorganizer.undo_plan(id).await?;
        return Ok(Json(MutationUndoReport {
            plan_id: Some(id),
            restored_files: report.restored_files,
            moved_back_files: 0,
            removed_files: 0,
            reindexed_dirs: 0,
            errors: report.errors,
        }));
    }
    let report = state
        .mutations
        .undo_plan(id, Some(state.scanner.as_ref()))
        .await?;
    // Coherencia undo↔incidencias (lote N3): deshacer una corrección de salud
    // de tags restaura el fichero defectuoso, y el audit instantáneo reabre
    // por huella las incidencias que el defecto vuelve a crear
    // (`upsert_issue`, crates/db/src/repository/audit_repo.rs: ON CONFLICT
    // reabre las `resolved`). Criterio de undo exitoso: el mismo que usa
    // `MutationManager::undo_plan` para marcar el plan como «undone»
    // (crates/library/src/mutations/plan.rs, `report.errors.is_empty()`).
    // Best-effort: el fichero ya está restaurado; si el audit falla solo se
    // loguea y el undo NO falla. El run queda en la bitácora (auditable).
    if plan.kind == "tag_health"
        && report.errors.is_empty()
        && let Err(e) = state.audit.run_instant().await
    {
        tracing::warn!(plan_id = %id, error = %e, "audit instantáneo tras undo de tag_health falló");
    }
    Ok(Json(report))
}

pub(super) async fn reorganize_preview(
    State(state): State<DaemonState>,
    Json(req): Json<ReorganizeRequest>,
) -> Result<Json<ReorganizePreview>, ApiError> {
    Ok(Json(state.reorganizer.preview(&req).await?))
}

pub(super) async fn reorganize_apply(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<ReorganizeApplyReport>, ApiError> {
    Ok(Json(state.reorganizer.apply_plan(req.plan_id).await?))
}

pub(super) async fn reorganize_undo(
    State(state): State<DaemonState>,
) -> Result<Json<ReorganizeUndoReport>, ApiError> {
    Ok(Json(state.reorganizer.undo_last().await?))
}

pub(super) async fn autotag_preview(
    State(state): State<DaemonState>,
    Json(req): Json<AutoTagPreviewRequest>,
) -> Result<Json<AutoTagPreviewResponse>, ApiError> {
    let items = state
        .tagger
        .preview_library(req.album_ids.as_deref(), req.limit.unwrap_or(20))
        .await?;
    Ok(Json(items))
}

pub(super) async fn autotag_plan(
    State(state): State<DaemonState>,
    Json(req): Json<AutoTagApplyRequest>,
) -> Result<Json<MutationPlanCreated>, ApiError> {
    let plan = state
        .tagger
        .plan_library(
            &req.assignments,
            req.embed_cover,
            req.use_style_as_genre,
            state.tag_editor.as_ref(),
        )
        .await?;
    Ok(Json(plan))
}

pub(super) async fn autotag_apply(
    State(state): State<DaemonState>,
    Json(req): Json<ApplyMutationPlanRequest>,
) -> Result<Json<AutoTagApplyReport>, ApiError> {
    let report = state
        .tagger
        .apply_library_plan(
            req.plan_id,
            state.tag_editor.as_ref(),
            state.scanner.as_ref(),
        )
        .await?;
    Ok(Json(report))
}

pub(super) async fn list_genres(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<GenreCount>>, ApiError> {
    let rows = state.db.list_genres().await?;
    Ok(Json(
        rows.into_iter()
            .map(|(name, count)| GenreCount { name, count })
            .collect(),
    ))
}

pub(super) async fn list_library_roots(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<LibraryRoot>>, ApiError> {
    Ok(Json(state.db.list_library_roots().await?))
}

pub(super) async fn add_library_root(
    State(state): State<DaemonState>,
    Json(req): Json<LibraryRootRequest>,
) -> Result<Json<LibraryRoot>, ApiError> {
    let root_path = normalize_library_root(&req.root_path);
    if root_path.trim().is_empty() {
        return Err(CoreError::InvalidInput("root_path cannot be empty".to_string()).into());
    }
    let now = Utc::now();
    let root = LibraryRoot {
        root_path,
        label: req.label,
        scan_enabled: true,
        write_enabled: false,
        last_scanned_at: None,
        created_at: now,
        updated_at: now,
    };
    state.db.upsert_library_root(&root).await?;
    Ok(Json(root))
}

pub(super) async fn set_library_root_write(
    State(state): State<DaemonState>,
    Json(req): Json<SetLibraryRootWriteRequest>,
) -> Result<Json<LibraryRoot>, ApiError> {
    let root_path = normalize_library_root(std::path::Path::new(&req.root_path));
    state
        .db
        .set_library_root_write_enabled(&root_path, req.write_enabled)
        .await?;
    let root = state
        .db
        .list_library_roots()
        .await?
        .into_iter()
        .find(|root| root.root_path == root_path)
        .ok_or_else(|| CoreError::NotFound(format!("library root not found: {root_path}")))?;
    Ok(Json(root))
}

pub(super) async fn remove_library_root(
    State(state): State<DaemonState>,
    Json(req): Json<RemoveLibraryRootRequest>,
) -> Result<StatusCode, ApiError> {
    let root_path = normalize_library_root(&req.root_path);
    state.db.delete_library_root(&root_path).await?;
    Ok(StatusCode::NO_CONTENT)
}

struct CoverSource {
    bytes: Vec<u8>,
    mime: String,
}

async fn load_album_cover_source(album: &AlbumWithTracks) -> CoreResult<Option<CoverSource>> {
    if let Some(ref cover_path) = album.album.cover_path {
        let p = PathBuf::from(cover_path);
        if p.is_file() {
            let bytes = tokio::fs::read(&p).await?;
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let mime = match ext.as_str() {
                "png" => "image/png",
                "webp" => "image/webp",
                _ => "image/jpeg",
            };
            return Ok(Some(CoverSource {
                bytes,
                mime: mime.to_string(),
            }));
        }
    }

    let track_path = album
        .tracks
        .iter()
        .find(|t| t.missing_at.is_none())
        .or_else(|| album.tracks.first())
        .map(|t| PathBuf::from(&t.file_path));
    if let Some(path) = track_path
        && path.is_file()
    {
        let cover = tokio::task::spawn_blocking(move || LoftyMetadataStore.read_cover_art(&path))
            .await
            .map_err(|e| CoreError::Internal(format!("cover art task failed: {e}")))?;
        if let Ok(Some((bytes, mime))) = cover {
            return Ok(Some(CoverSource { bytes, mime }));
        }
    }
    Ok(None)
}

pub(super) fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|raw| {
            raw.split(',')
                .any(|part| part.trim() == etag || part.trim() == "*")
        })
}

pub(super) fn attach_cache_headers(
    mut response: Response,
    etag: &str,
    mime: Option<&str>,
) -> Response {
    if let Some(mime) = mime
        && let Ok(value) = HeaderValue::from_str(mime)
    {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    if let Ok(value) = HeaderValue::from_str(etag) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400, stale-while-revalidate=604800"),
    );
    response
}

pub(super) async fn get_album_cover(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Query(q): Query<CoverQuery>,
) -> Result<Response, ApiError> {
    let album = state
        .db
        .get_album(id)
        .await?
        .ok_or_else(|| CoreError::NotFound(format!("album {id} not found")))?;

    let source = load_album_cover_source(&album)
        .await?
        .ok_or_else(|| CoreError::NotFound("no cover art found for album".to_string()))?;

    let source_hash = CoverCache::hash_bytes(&source.bytes);
    let (served_bytes, served_mime) = match q.size {
        Some(size) => match state
            .cover_cache
            .thumbnail(&source_hash, &source.bytes, &source.mime, size)
            .await
        {
            Ok(thumb) => (thumb, "image/jpeg".to_string()),
            Err(e) => {
                tracing::warn!(album_id = %id, error = %e, "cover thumbnail failed; serving original");
                (source.bytes, source.mime)
            }
        },
        None => (source.bytes, source.mime),
    };

    let etag = format!("\"{}\"", CoverCache::hash_bytes(&served_bytes));
    if etag_matches(&headers, &etag) {
        return Ok(attach_cache_headers(
            StatusCode::NOT_MODIFIED.into_response(),
            &etag,
            None,
        ));
    }
    Ok(attach_cache_headers(
        served_bytes.into_response(),
        &etag,
        Some(&served_mime),
    ))
}

pub(super) async fn resolve_review(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
    Json(req): Json<ResolveReviewRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .pipeline
        .resolve_review(id, &req.status, req.selected_release_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
