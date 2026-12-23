use soulcrate_core::{
    DownloadRecord, SoulseekChatMessage, SoulseekClient, SoulseekContact, SoulseekCredentials,
    SoulseekRoom, SoulseekRoomMessage, SoulseekRoomSummary, SoulseekUpload, UserDirectoryTree,
};
use soulcrate_soulseek::{AlbumSearchGroup, AntiLeecherSettings, AntiLeecherStatus};
use std::path::PathBuf;
use tauri::State;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{SoulseekStatusResponse, UiState};

#[tauri::command]
pub(crate) async fn list_downloads(
    state: State<'_, UiState>,
) -> Result<Vec<DownloadRecord>, String> {
    state.db.list_downloads().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_connect(
    state: State<'_, UiState>,
    creds: SoulseekCredentials,
) -> Result<(), String> {
    state
        .soulseek
        .connect(creds, CancellationToken::new())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_disconnect(state: State<'_, UiState>) -> Result<(), String> {
    state.soulseek.disconnect().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_status(
    state: State<'_, UiState>,
) -> Result<SoulseekStatusResponse, String> {
    let shared_dirs = state
        .soulseek
        .persisted_shared_dirs()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|dir| dir.to_string_lossy().to_string())
        .collect();
    let away = state.soulseek.is_away().await.map_err(|e| e.to_string())?;
    Ok(SoulseekStatusResponse {
        connected: state.soulseek.is_connected().await,
        listen_port: state.soulseek.bound_listen_port().await,
        upload_limit_bps: state.soulseek.upload_limit_bps(),
        shared_dirs,
        away,
    })
}

#[tauri::command]
pub(crate) async fn soulseek_browse_user(
    state: State<'_, UiState>,
    username: String,
) -> Result<UserDirectoryTree, String> {
    state
        .soulseek
        .browse_user(&username)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) fn soulseek_anti_leecher_status(state: State<'_, UiState>) -> AntiLeecherStatus {
    state.soulseek.anti_leecher_status()
}

#[tauri::command]
pub(crate) async fn soulseek_update_anti_leecher(
    state: State<'_, UiState>,
    settings: AntiLeecherSettings,
) -> Result<AntiLeecherStatus, String> {
    state
        .soulseek
        .update_anti_leecher(settings)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_room_search(
    state: State<'_, UiState>,
    room: String,
    query: String,
) -> Result<Uuid, String> {
    state
        .soulseek
        .room_search(&room, &query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_update_shares(
    state: State<'_, UiState>,
    dirs: Vec<PathBuf>,
) -> Result<usize, String> {
    state
        .soulseek
        .update_shared_index(&dirs)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_search(
    state: State<'_, UiState>,
    query: String,
) -> Result<Uuid, String> {
    state
        .soulseek
        .search(&query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_search_results(
    state: State<'_, UiState>,
    search_id: Uuid,
) -> Result<Vec<AlbumSearchGroup>, String> {
    Ok(state.soulseek.get_search_results(search_id).await)
}

#[tauri::command]
pub(crate) async fn soulseek_enqueue_album(
    state: State<'_, UiState>,
    username: String,
    files: Vec<String>,
    batch_id: Option<String>,
) -> Result<Vec<Uuid>, String> {
    let batch = batch_id.or_else(|| Some(Uuid::new_v4().to_string()));
    let mut ids = Vec::with_capacity(files.len());
    for remote_path in files {
        let id = state
            .soulseek
            .enqueue_download(&username, &remote_path, batch.clone())
            .await
            .map_err(|e| e.to_string())?;
        ids.push(id);
    }
    Ok(ids)
}

#[tauri::command]
pub(crate) async fn soulseek_cancel_download(
    state: State<'_, UiState>,
    download_id: Uuid,
) -> Result<(), String> {
    state
        .soulseek
        .cancel_download(download_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_list_contacts(
    state: State<'_, UiState>,
) -> Result<Vec<SoulseekContact>, String> {
    state
        .soulseek
        .list_contacts()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_add_contact(
    state: State<'_, UiState>,
    username: String,
) -> Result<SoulseekContact, String> {
    state
        .soulseek
        .add_contact(&username)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_remove_contact(
    state: State<'_, UiState>,
    username: String,
) -> Result<(), String> {
    state
        .soulseek
        .remove_contact(&username)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_refresh_contact(
    state: State<'_, UiState>,
    username: String,
) -> Result<(), String> {
    state
        .soulseek
        .refresh_contact(&username)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_chat_history(
    state: State<'_, UiState>,
    username: String,
    limit: Option<u32>,
) -> Result<Vec<SoulseekChatMessage>, String> {
    state
        .soulseek
        .chat_history(&username, limit.unwrap_or(200))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_send_chat(
    state: State<'_, UiState>,
    username: String,
    message: String,
) -> Result<SoulseekChatMessage, String> {
    state
        .soulseek
        .send_private_message(&username, &message)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_set_away(state: State<'_, UiState>, away: bool) -> Result<(), String> {
    state
        .soulseek
        .set_away(away)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_list_uploads(
    state: State<'_, UiState>,
    limit: Option<u32>,
) -> Result<Vec<SoulseekUpload>, String> {
    state
        .soulseek
        .list_uploads(limit.unwrap_or(100))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_cancel_upload(
    state: State<'_, UiState>,
    username: String,
    remote_path: String,
) -> Result<bool, String> {
    state
        .soulseek
        .cancel_upload(&username, &remote_path)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_set_upload_limit(
    state: State<'_, UiState>,
    limit_bps: Option<u64>,
) -> Result<(), String> {
    state
        .soulseek
        .set_upload_limit_bps(limit_bps)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_list_rooms(
    state: State<'_, UiState>,
) -> Result<Vec<SoulseekRoom>, String> {
    state.soulseek.list_rooms().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_join_room(
    state: State<'_, UiState>,
    room: String,
) -> Result<(), String> {
    state
        .soulseek
        .join_room(&room)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_leave_room(
    state: State<'_, UiState>,
    room: String,
) -> Result<(), String> {
    state
        .soulseek
        .leave_room(&room)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_room_history(
    state: State<'_, UiState>,
    room: String,
    limit: Option<u32>,
) -> Result<Vec<SoulseekRoomMessage>, String> {
    state
        .soulseek
        .room_history(&room, limit.unwrap_or(200))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_send_room_message(
    state: State<'_, UiState>,
    room: String,
    message: String,
) -> Result<SoulseekRoomMessage, String> {
    state
        .soulseek
        .send_room_message(&room, &message)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_room_directory(
    state: State<'_, UiState>,
) -> Result<Vec<SoulseekRoomSummary>, String> {
    state
        .soulseek
        .list_room_directory()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_refresh_room_directory(
    state: State<'_, UiState>,
) -> Result<(), String> {
    state
        .soulseek
        .refresh_room_directory()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn soulseek_process_staged_downloads(
    state: State<'_, UiState>,
) -> Result<usize, String> {
    state
        .pipeline
        .scan_pending_batches()
        .await
        .map_err(|e| e.to_string())
}
