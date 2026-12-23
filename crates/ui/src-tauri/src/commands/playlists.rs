use soulcrate_core::{
    FavoriteSetRequest, Playlist, PlaylistAddTracksRequest, PlaylistCreateRequest,
    PlaylistWithTracks, RatingSetRequest,
};
use tauri::State;
use uuid::Uuid;

use crate::UiState;

#[tauri::command]
pub(crate) async fn list_playlists(state: State<'_, UiState>) -> Result<Vec<Playlist>, String> {
    state.db.list_playlists().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn create_playlist(
    state: State<'_, UiState>,
    req: PlaylistCreateRequest,
) -> Result<Playlist, String> {
    state
        .db
        .create_playlist(&req)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn get_playlist(
    state: State<'_, UiState>,
    playlist_id: Uuid,
) -> Result<PlaylistWithTracks, String> {
    state
        .db
        .get_playlist(playlist_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("playlist {playlist_id} not found"))
}

#[tauri::command]
pub(crate) async fn delete_playlist(
    state: State<'_, UiState>,
    playlist_id: Uuid,
) -> Result<(), String> {
    state
        .db
        .delete_playlist(playlist_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn add_playlist_tracks(
    state: State<'_, UiState>,
    playlist_id: Uuid,
    req: PlaylistAddTracksRequest,
) -> Result<PlaylistWithTracks, String> {
    state
        .db
        .add_tracks_to_playlist(playlist_id, &req.track_ids)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn remove_playlist_track(
    state: State<'_, UiState>,
    playlist_id: Uuid,
    track_id: Uuid,
) -> Result<PlaylistWithTracks, String> {
    state
        .db
        .remove_track_from_playlist(playlist_id, track_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn set_favorite(
    state: State<'_, UiState>,
    req: FavoriteSetRequest,
) -> Result<(), String> {
    state
        .db
        .set_favorite(req.item_type, req.item_id, req.favorite)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn set_rating(
    state: State<'_, UiState>,
    req: RatingSetRequest,
) -> Result<(), String> {
    state
        .db
        .set_rating(req.item_type, req.item_id, req.rating)
        .await
        .map_err(|e| e.to_string())
}
