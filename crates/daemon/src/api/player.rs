use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Json;
use serde::Deserialize;

use soulcrate_core::{
    CoreError, LibraryRepository, PlayableTrack, PlayerSnapshot, ReplayGainInfo, ReplayGainMode,
    TrackListItem,
};
use std::path::PathBuf;
use uuid::Uuid;

use super::{ApiError, DaemonState};

#[derive(Debug, Deserialize)]
pub struct PlayAlbumRequest {
    pub album_id: Uuid,
    pub start_index: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct PlayTracksRequest {
    pub track_ids: Vec<Uuid>,
    pub start_index: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct EnqueueTracksRequest {
    pub track_ids: Vec<Uuid>,
    #[serde(default)]
    pub play_next: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PlayerCommandRequest {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek { position_ms: u64 },
    SetVolume { volume: f32 },
    SetMuted { muted: bool },
    SetReplayGain { mode: ReplayGainMode },
}

pub(super) async fn player_status(State(state): State<DaemonState>) -> Json<PlayerSnapshot> {
    Json(state.player.snapshot())
}

pub(super) async fn player_command(
    State(state): State<DaemonState>,
    Json(cmd): Json<PlayerCommandRequest>,
) -> Result<StatusCode, ApiError> {
    match cmd {
        PlayerCommandRequest::Play => state.player.play().await?,
        PlayerCommandRequest::Pause => state.player.pause().await?,
        PlayerCommandRequest::Stop => state.player.stop().await?,
        PlayerCommandRequest::Next => state.player.next().await?,
        PlayerCommandRequest::Previous => state.player.previous().await?,
        PlayerCommandRequest::Seek { position_ms } => state.player.seek(position_ms).await?,
        PlayerCommandRequest::SetVolume { volume } => state.player.set_volume(volume).await?,
        PlayerCommandRequest::SetMuted { muted } => state.player.set_muted(muted).await?,
        PlayerCommandRequest::SetReplayGain { mode } => {
            state.player.set_replay_gain_mode(mode).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn play_album(
    State(state): State<DaemonState>,
    Json(req): Json<PlayAlbumRequest>,
) -> Result<Json<PlayerSnapshot>, ApiError> {
    let album = state
        .db
        .get_album(req.album_id)
        .await?
        .ok_or_else(|| CoreError::NotFound(format!("album {} not found", req.album_id)))?;

    let tracks: Vec<PlayableTrack> = album
        .tracks
        .iter()
        .filter(|t| t.missing_at.is_none())
        .map(|t| PlayableTrack {
            track_id: t.id,
            file_path: PathBuf::from(&t.file_path),
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: album.album.title.clone(),
            duration_ms: u64::try_from(t.duration_ms).unwrap_or(0),
            replay_gain: ReplayGainInfo {
                track_gain_db: t.rg_track_gain_db,
                track_peak: t.rg_track_peak,
                album_gain_db: t.rg_album_gain_db,
                album_peak: t.rg_album_peak,
            },
        })
        .collect();

    if tracks.is_empty() {
        return Err(CoreError::InvalidInput("album has no tracks".to_string()).into());
    }

    let start = req.start_index.unwrap_or(0).min(tracks.len() - 1);
    let track_ids: Vec<Uuid> = tracks.iter().map(|t| t.track_id).collect();
    state.db.save_player_queue(&track_ids, start).await?;
    state.player.set_queue(tracks, start).await?;
    state.player.play().await?;
    Ok(Json(state.player.snapshot()))
}

pub(super) async fn play_tracks(
    State(state): State<DaemonState>,
    Json(req): Json<PlayTracksRequest>,
) -> Result<Json<PlayerSnapshot>, ApiError> {
    let items: Vec<TrackListItem> = state.db.list_tracks_by_ids(&req.track_ids).await?;
    let tracks: Vec<PlayableTrack> = items.iter().map(TrackListItem::to_playable).collect();
    if tracks.is_empty() {
        return Err(CoreError::InvalidInput("no playable tracks selected".to_string()).into());
    }
    let start = req.start_index.unwrap_or(0).min(tracks.len() - 1);
    let track_ids: Vec<Uuid> = tracks.iter().map(|t| t.track_id).collect();
    state.db.save_player_queue(&track_ids, start).await?;
    state.player.set_queue(tracks, start).await?;
    state.player.play().await?;
    Ok(Json(state.player.snapshot()))
}

pub(super) async fn enqueue_tracks(
    State(state): State<DaemonState>,
    Json(req): Json<EnqueueTracksRequest>,
) -> Result<Json<PlayerSnapshot>, ApiError> {
    if req.track_ids.is_empty() {
        return Err(CoreError::InvalidInput("no tracks selected".to_string()).into());
    }
    let items: Vec<TrackListItem> = state.db.list_tracks_by_ids(&req.track_ids).await?;
    let tracks: Vec<PlayableTrack> = items.iter().map(TrackListItem::to_playable).collect();
    if tracks.is_empty() {
        return Err(CoreError::InvalidInput("no playable tracks selected".to_string()).into());
    }
    let added_ids: Vec<Uuid> = tracks.iter().map(|t| t.track_id).collect();
    let (mut queue_ids, queue_index) = state.db.load_player_queue().await?;
    if req.play_next {
        let insert_at = (queue_index + 1).min(queue_ids.len());
        queue_ids.splice(insert_at..insert_at, added_ids);
    } else {
        queue_ids.extend(added_ids);
    }
    state.db.save_player_queue(&queue_ids, queue_index).await?;
    state.player.enqueue(tracks, req.play_next).await?;
    Ok(Json(state.player.snapshot()))
}
