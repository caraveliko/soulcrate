use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Json;
use serde::{Deserialize, Serialize};

use soulcrate_core::{
    DownloadRecord, SoulseekChatMessage, SoulseekClient, SoulseekContact, SoulseekCredentials,
    SoulseekRoom, SoulseekRoomMessage, SoulseekRoomSummary, SoulseekUpload, UserDirectoryTree,
};
use soulcrate_soulseek::{AlbumSearchGroup, AntiLeecherSettings, AntiLeecherStatus};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{ApiError, DaemonState};

#[derive(Debug, Serialize)]
pub struct SoulseekStatusResponse {
    pub connected: bool,
    pub listen_port: Option<u16>,
    pub upload_limit_bps: Option<u64>,
    pub shared_dirs: Vec<String>,
    pub away: bool,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekSharesRequest {
    pub dirs: Vec<PathBuf>,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekSearchRequest {
    pub query: String,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekEnqueueRequest {
    pub username: String,
    pub files: Vec<String>,
    pub batch_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekContactRequest {
    pub username: String,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekChatRequest {
    pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekChatQuery {
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekAwayRequest {
    pub away: bool,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekUploadsQuery {
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekCancelUploadRequest {
    pub username: String,
    pub remote_path: String,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekUploadLimitRequest {
    pub limit_bps: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekRoomRequest {
    pub room: String,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekRoomHistoryQuery {
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct SoulseekRoomMessageRequest {
    pub message: String,
}

pub(super) async fn soulseek_process_staged_downloads(
    State(state): State<DaemonState>,
) -> Result<Json<usize>, ApiError> {
    let scheduled = state.pipeline.scan_pending_batches().await?;
    Ok(Json(scheduled))
}

pub(super) async fn list_downloads(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<DownloadRecord>>, ApiError> {
    let items = state.db.list_downloads().await?;
    Ok(Json(items))
}

pub(super) async fn soulseek_connect(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekCredentials>,
) -> Result<StatusCode, ApiError> {
    state
        .soulseek
        .connect(req, CancellationToken::new())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_disconnect(
    State(state): State<DaemonState>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.disconnect().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_status(
    State(state): State<DaemonState>,
) -> Json<SoulseekStatusResponse> {
    let shared_dirs = state
        .soulseek
        .persisted_shared_dirs()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|dir| dir.to_string_lossy().to_string())
        .collect();
    let away = state.soulseek.is_away().await.unwrap_or(false);
    Json(SoulseekStatusResponse {
        connected: state.soulseek.is_connected().await,
        listen_port: state.soulseek.bound_listen_port().await,
        upload_limit_bps: state.soulseek.upload_limit_bps(),
        shared_dirs,
        away,
    })
}

pub(super) async fn soulseek_browse_user(
    State(state): State<DaemonState>,
    Path(username): Path<String>,
) -> Result<Json<UserDirectoryTree>, ApiError> {
    Ok(Json(state.soulseek.browse_user(&username).await?))
}

pub(super) async fn soulseek_anti_leecher(
    State(state): State<DaemonState>,
) -> Json<AntiLeecherStatus> {
    Json(state.soulseek.anti_leecher_status())
}

pub(super) async fn soulseek_update_anti_leecher(
    State(state): State<DaemonState>,
    Json(settings): Json<AntiLeecherSettings>,
) -> Result<Json<AntiLeecherStatus>, ApiError> {
    Ok(Json(state.soulseek.update_anti_leecher(settings).await?))
}

pub(super) async fn soulseek_room_search(
    State(state): State<DaemonState>,
    Path(room): Path<String>,
    Json(req): Json<SoulseekSearchRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let search_id = state.soulseek.room_search(&room, &req.query).await?;
    Ok(Json(serde_json::json!({ "search_id": search_id })))
}

pub(super) async fn soulseek_update_shares(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekSharesRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let indexed = state.soulseek.update_shared_index(&req.dirs).await?;
    Ok(Json(serde_json::json!({ "indexed_files": indexed })))
}

pub(super) async fn soulseek_search(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekSearchRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let search_id = state.soulseek.search(&req.query).await?;
    Ok(Json(serde_json::json!({ "search_id": search_id })))
}

pub(super) async fn soulseek_search_results(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
) -> Json<Vec<AlbumSearchGroup>> {
    Json(state.soulseek.get_search_results(id).await)
}

pub(super) async fn soulseek_enqueue_album(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekEnqueueRequest>,
) -> Result<Json<Vec<Uuid>>, ApiError> {
    let batch_id = req.batch_id.or_else(|| Some(Uuid::new_v4().to_string()));
    let mut ids = Vec::with_capacity(req.files.len());
    for remote_path in req.files {
        let id = state
            .soulseek
            .enqueue_download(&req.username, &remote_path, batch_id.clone())
            .await?;
        ids.push(id);
    }
    Ok(Json(ids))
}

pub(super) async fn soulseek_cancel_download(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.cancel_download(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_list_contacts(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<SoulseekContact>>, ApiError> {
    Ok(Json(state.soulseek.list_contacts().await?))
}

pub(super) async fn soulseek_add_contact(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekContactRequest>,
) -> Result<Json<SoulseekContact>, ApiError> {
    Ok(Json(state.soulseek.add_contact(&req.username).await?))
}

pub(super) async fn soulseek_remove_contact(
    State(state): State<DaemonState>,
    Path(username): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.remove_contact(&username).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_refresh_contact(
    State(state): State<DaemonState>,
    Path(username): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.refresh_contact(&username).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_chat_history(
    State(state): State<DaemonState>,
    Path(username): Path<String>,
    Query(query): Query<SoulseekChatQuery>,
) -> Result<Json<Vec<SoulseekChatMessage>>, ApiError> {
    let limit = query.limit.unwrap_or(200);
    Ok(Json(state.soulseek.chat_history(&username, limit).await?))
}

pub(super) async fn soulseek_send_chat(
    State(state): State<DaemonState>,
    Path(username): Path<String>,
    Json(req): Json<SoulseekChatRequest>,
) -> Result<Json<SoulseekChatMessage>, ApiError> {
    Ok(Json(
        state
            .soulseek
            .send_private_message(&username, &req.message)
            .await?,
    ))
}

pub(super) async fn soulseek_set_away(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekAwayRequest>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.set_away(req.away).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_list_uploads(
    State(state): State<DaemonState>,
    Query(query): Query<SoulseekUploadsQuery>,
) -> Result<Json<Vec<SoulseekUpload>>, ApiError> {
    let limit = query.limit.unwrap_or(100);
    Ok(Json(state.soulseek.list_uploads(limit).await?))
}

pub(super) async fn soulseek_cancel_upload(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekCancelUploadRequest>,
) -> Result<Json<bool>, ApiError> {
    Ok(Json(
        state
            .soulseek
            .cancel_upload(&req.username, &req.remote_path)
            .await?,
    ))
}

pub(super) async fn soulseek_set_upload_limit(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekUploadLimitRequest>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.set_upload_limit_bps(req.limit_bps).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_list_rooms(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<SoulseekRoom>>, ApiError> {
    Ok(Json(state.soulseek.list_rooms().await?))
}

pub(super) async fn soulseek_join_room(
    State(state): State<DaemonState>,
    Json(req): Json<SoulseekRoomRequest>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.join_room(&req.room).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_leave_room(
    State(state): State<DaemonState>,
    Path(room): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.leave_room(&room).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn soulseek_room_history(
    State(state): State<DaemonState>,
    Path(room): Path<String>,
    Query(query): Query<SoulseekRoomHistoryQuery>,
) -> Result<Json<Vec<SoulseekRoomMessage>>, ApiError> {
    let limit = query.limit.unwrap_or(200);
    Ok(Json(state.soulseek.room_history(&room, limit).await?))
}

pub(super) async fn soulseek_send_room_message(
    State(state): State<DaemonState>,
    Path(room): Path<String>,
    Json(req): Json<SoulseekRoomMessageRequest>,
) -> Result<Json<SoulseekRoomMessage>, ApiError> {
    Ok(Json(
        state
            .soulseek
            .send_room_message(&room, &req.message)
            .await?,
    ))
}

pub(super) async fn soulseek_room_directory(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<SoulseekRoomSummary>>, ApiError> {
    Ok(Json(state.soulseek.list_room_directory().await?))
}

pub(super) async fn soulseek_refresh_room_directory(
    State(state): State<DaemonState>,
) -> Result<StatusCode, ApiError> {
    state.soulseek.refresh_room_directory().await?;
    Ok(StatusCode::NO_CONTENT)
}
