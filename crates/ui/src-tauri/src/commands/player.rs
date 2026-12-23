use soulcrate_core::{
    LibraryRepository, PlayableTrack, PlayerSnapshot, ReplayGainInfo, ReplayGainMode, TrackListItem,
};
use std::path::PathBuf;
use tauri::State;
use uuid::Uuid;

use crate::UiState;

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) fn player_snapshot(state: State<'_, UiState>) -> PlayerSnapshot {
    state.player.snapshot()
}

#[tauri::command]
pub(crate) async fn player_play(state: State<'_, UiState>) -> Result<(), String> {
    state.player.play().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn player_pause(state: State<'_, UiState>) -> Result<(), String> {
    state.player.pause().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn player_stop(state: State<'_, UiState>) -> Result<(), String> {
    state.player.stop().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn player_set_volume(
    state: State<'_, UiState>,
    volume: f32,
) -> Result<(), String> {
    state
        .player
        .set_volume(volume)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn player_play_album(
    state: State<'_, UiState>,
    album_id: Uuid,
    start_index: Option<usize>,
) -> Result<PlayerSnapshot, String> {
    let album = state
        .db
        .get_album(album_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("album {album_id} not found"))?;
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
        return Err("album has no tracks".to_string());
    }
    let start = start_index.unwrap_or(0).min(tracks.len() - 1);
    let track_ids: Vec<Uuid> = tracks.iter().map(|t| t.track_id).collect();
    state
        .db
        .save_player_queue(&track_ids, start)
        .await
        .map_err(|e| e.to_string())?;
    state
        .player
        .set_queue(tracks, start)
        .await
        .map_err(|e| e.to_string())?;
    state.player.play().await.map_err(|e| e.to_string())?;
    Ok(state.player.snapshot())
}

#[tauri::command]
pub(crate) async fn player_play_tracks(
    state: State<'_, UiState>,
    track_ids: Vec<Uuid>,
    start_index: Option<usize>,
) -> Result<PlayerSnapshot, String> {
    let items: Vec<TrackListItem> = state
        .db
        .list_tracks_by_ids(&track_ids)
        .await
        .map_err(|e| e.to_string())?;
    let tracks: Vec<PlayableTrack> = items.iter().map(TrackListItem::to_playable).collect();
    if tracks.is_empty() {
        return Err("no playable tracks selected".to_string());
    }
    let start = start_index.unwrap_or(0).min(tracks.len() - 1);
    let track_ids: Vec<Uuid> = tracks.iter().map(|t| t.track_id).collect();
    state
        .db
        .save_player_queue(&track_ids, start)
        .await
        .map_err(|e| e.to_string())?;
    state
        .player
        .set_queue(tracks, start)
        .await
        .map_err(|e| e.to_string())?;
    state.player.play().await.map_err(|e| e.to_string())?;
    Ok(state.player.snapshot())
}

#[tauri::command]
pub(crate) async fn player_enqueue(
    state: State<'_, UiState>,
    track_ids: Vec<Uuid>,
    play_next: bool,
) -> Result<PlayerSnapshot, String> {
    if track_ids.is_empty() {
        return Err("no tracks selected".to_string());
    }
    let items: Vec<TrackListItem> = state
        .db
        .list_tracks_by_ids(&track_ids)
        .await
        .map_err(|e| e.to_string())?;
    let tracks: Vec<PlayableTrack> = items.iter().map(TrackListItem::to_playable).collect();
    if tracks.is_empty() {
        return Err("no playable tracks selected".to_string());
    }
    let added_ids: Vec<Uuid> = tracks.iter().map(|t| t.track_id).collect();
    let (mut queue_ids, queue_index) = state
        .db
        .load_player_queue()
        .await
        .map_err(|e| e.to_string())?;
    if play_next {
        let insert_at = (queue_index + 1).min(queue_ids.len());
        queue_ids.splice(insert_at..insert_at, added_ids);
    } else {
        queue_ids.extend(added_ids);
    }
    state
        .db
        .save_player_queue(&queue_ids, queue_index)
        .await
        .map_err(|e| e.to_string())?;
    state
        .player
        .enqueue(tracks, play_next)
        .await
        .map_err(|e| e.to_string())?;
    Ok(state.player.snapshot())
}

#[tauri::command]
pub(crate) async fn player_next(state: State<'_, UiState>) -> Result<(), String> {
    state.player.next().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn player_previous(state: State<'_, UiState>) -> Result<(), String> {
    state.player.previous().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn player_seek(state: State<'_, UiState>, position_ms: u64) -> Result<(), String> {
    state
        .player
        .seek(position_ms)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn player_set_muted(state: State<'_, UiState>, muted: bool) -> Result<(), String> {
    state
        .player
        .set_muted(muted)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn player_set_replay_gain(
    state: State<'_, UiState>,
    mode: ReplayGainMode,
) -> Result<(), String> {
    state
        .player
        .set_replay_gain_mode(mode)
        .await
        .map_err(|e| e.to_string())
}
