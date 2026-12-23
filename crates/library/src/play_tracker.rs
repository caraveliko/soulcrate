use soulcrate_core::{
    AppEvent, AudioPlayer, CoreResult, EventBus, LibraryRepository, PlaybackState,
};
use std::sync::Arc;
use uuid::Uuid;

/// Spawns a background task that records play counts/history when a new track
/// starts playing and persists the current queue index.
#[must_use]
pub fn spawn_play_tracker(
    bus: &EventBus,
    repo: Arc<dyn LibraryRepository>,
    player: Arc<dyn AudioPlayer>,
) -> tokio::task::JoinHandle<()> {
    let mut rx = bus.subscribe();
    tokio::spawn(async move {
        let mut last_track: Option<Uuid> = None;
        loop {
            match rx.recv().await {
                Ok(AppEvent::PlaybackStateChanged {
                    state,
                    current_track_id,
                }) => match state {
                    PlaybackState::Stopped => last_track = None,
                    PlaybackState::Playing => {
                        if let Some(track_id) = current_track_id
                            && last_track != Some(track_id)
                        {
                            last_track = Some(track_id);
                            if let Err(e) = repo.record_play(track_id).await {
                                tracing::warn!(
                                    track_id = %track_id,
                                    error = %e,
                                    "failed to record track play"
                                );
                            }
                        }
                        let snapshot = player.snapshot();
                        if let Err(e) = repo.save_queue_index(snapshot.queue_index).await {
                            tracing::warn!(error = %e, "failed to persist queue index");
                        }
                    }
                    PlaybackState::Paused => {}
                },
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

/// Restores the persisted queue (without autoplay) into the player.
pub async fn restore_player_queue(
    repo: &dyn LibraryRepository,
    player: &dyn AudioPlayer,
) -> CoreResult<bool> {
    let (track_ids, queue_index) = repo.load_player_queue().await?;
    if track_ids.is_empty() {
        return Ok(false);
    }
    let tracks = repo.queued_playables(&track_ids).await?;
    if tracks.is_empty() {
        return Ok(false);
    }
    player.set_queue(tracks, queue_index).await?;
    Ok(true)
}
