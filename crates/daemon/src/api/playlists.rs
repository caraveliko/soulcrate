use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Json;

use soulcrate_core::{
    CoreError, FavoriteSetRequest, Playlist, PlaylistAddTracksRequest, PlaylistCreateRequest,
    PlaylistWithTracks, RatingSetRequest,
};
use uuid::Uuid;

use super::{ApiError, DaemonState};

pub(super) async fn list_playlists(
    State(state): State<DaemonState>,
) -> Result<Json<Vec<Playlist>>, ApiError> {
    Ok(Json(state.db.list_playlists().await?))
}

pub(super) async fn create_playlist(
    State(state): State<DaemonState>,
    Json(req): Json<PlaylistCreateRequest>,
) -> Result<Json<Playlist>, ApiError> {
    Ok(Json(state.db.create_playlist(&req).await?))
}

pub(super) async fn get_playlist(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
) -> Result<Json<PlaylistWithTracks>, ApiError> {
    state
        .db
        .get_playlist(id)
        .await?
        .map(Json)
        .ok_or_else(|| CoreError::NotFound(format!("playlist {id} not found")).into())
}

pub(super) async fn delete_playlist(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    state.db.delete_playlist(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn add_playlist_tracks(
    State(state): State<DaemonState>,
    Path(id): Path<Uuid>,
    Json(req): Json<PlaylistAddTracksRequest>,
) -> Result<Json<PlaylistWithTracks>, ApiError> {
    Ok(Json(
        state.db.add_tracks_to_playlist(id, &req.track_ids).await?,
    ))
}

pub(super) async fn remove_playlist_track(
    State(state): State<DaemonState>,
    Path((id, track_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<PlaylistWithTracks>, ApiError> {
    Ok(Json(
        state.db.remove_track_from_playlist(id, track_id).await?,
    ))
}

pub(super) async fn set_favorite(
    State(state): State<DaemonState>,
    Json(req): Json<FavoriteSetRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .db
        .set_favorite(req.item_type, req.item_id, req.favorite)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn set_rating(
    State(state): State<DaemonState>,
    Json(req): Json<RatingSetRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .db
        .set_rating(req.item_type, req.item_id, req.rating)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
