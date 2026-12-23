use crate::models::{AudioFormat, DownloadStatus, PlaybackState, SoulseekRoom, SoulseekRoomUser};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use uuid::Uuid;

/// Internal asynchronous broadcast event bus decoupling core services from UI/API.
#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<AppEvent>,
}

impl EventBus {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self { tx }
    }

    pub fn publish(&self, event: AppEvent) {
        let _ = self.tx.send(event);
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.tx.subscribe()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "payload")]
pub enum AppEvent {
    // --- Soulseek P2P ---
    SoulseekConnectionChanged {
        connected: bool,
        username: Option<String>,
    },
    SearchResultsReceived {
        search_id: Uuid,
        count: usize,
    },
    DownloadProgress {
        download_id: Uuid,
        downloaded_bytes: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    DownloadStateChanged {
        download_id: Uuid,
        status: DownloadStatus,
        error: Option<String>,
    },
    /// A private chat message was sent or received (`from_self = true` for outgoing).
    SoulseekPrivateMessage {
        username: String,
        message: String,
        timestamp: i64,
        from_self: bool,
    },
    /// Presence/stats update for a user in the added-users list.
    SoulseekUserStatusChanged {
        username: String,
        status: u32,
        privileged: bool,
        avg_speed_bps: u32,
        shared_files: u32,
        shared_folders: u32,
    },
    /// Progress of an upload served to a peer.
    SoulseekUploadProgress {
        username: String,
        remote_path: String,
        uploaded_bytes: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    /// Lifecycle state change of an upload served to a peer.
    SoulseekUploadStateChanged {
        username: String,
        remote_path: String,
        status: String,
        error: Option<String>,
    },
    /// We joined a chat room (initial snapshot of its users).
    SoulseekRoomJoined {
        room: SoulseekRoom,
    },
    /// We left a chat room (or the server confirmed leaving it).
    SoulseekRoomLeft {
        room: String,
    },
    /// A user joined a chat room we are in.
    SoulseekRoomUserJoined {
        room: String,
        user: SoulseekRoomUser,
    },
    /// A user left a chat room we are in.
    SoulseekRoomUserLeft {
        room: String,
        username: String,
    },
    /// A chat-room message was sent or received.
    SoulseekRoomMessage {
        room: String,
        username: String,
        message: String,
        timestamp: i64,
        from_self: bool,
    },
    /// The public chat-room directory was refreshed.
    SoulseekRoomListUpdated {
        count: usize,
    },

    // --- Pipeline & Tagger ---
    CueSplitCompleted {
        batch_id: String,
        generated_tracks: usize,
    },
    AlbumMatched {
        batch_id: String,
        discogs_release_id: u64,
        score: f32,
    },
    ReviewRequired {
        review_id: Uuid,
        batch_id: String,
        best_score: f32,
        candidate_count: usize,
    },

    // --- Conversor ---
    ConversionStarted {
        job_id: Uuid,
        input_count: usize,
        target_format: AudioFormat,
    },
    ConversionProgress {
        job_id: Uuid,
        completed_tracks: usize,
        total_tracks: usize,
    },
    ConversionCompleted {
        job_id: Uuid,
        output_dir: String,
    },
    LossyToLosslessBlocked {
        job_id: Uuid,
        source_format: AudioFormat,
        target_format: AudioFormat,
    },

    // --- Biblioteca ---
    /// Emitted repeatedly while the directory walk is still discovering audio files.
    LibraryScanDiscovery {
        found_files: usize,
    },
    LibraryScanProgress {
        scanned_files: usize,
        indexed_tracks: usize,
    },
    AlbumAdded {
        album_id: Uuid,
        title: String,
        artist: String,
    },
    AlbumReplaced {
        old_album_id: Uuid,
        new_album_id: Uuid,
        reason: String,
    },
    AlbumRemoved {
        album_id: Uuid,
    },

    // --- Reproductor ---
    PlaybackStateChanged {
        state: PlaybackState,
        current_track_id: Option<Uuid>,
    },
    PlaybackPosition {
        track_id: Uuid,
        position_ms: u64,
        duration_ms: u64,
    },
    VolumeChanged {
        volume: f32,
        muted: bool,
    },

    // --- Sistema ---
    SystemWarning {
        component: String,
        message: String,
    },
    SystemError {
        component: String,
        message: String,
    },

    // --- Tag health audit ---
    /// Progreso del audit profundo (lote E): se emite al final de cada lote de
    /// ficheros, en la pausa (cancelación) y en la finalización del run.
    /// `processed` es acumulativo de la cadena pausa/reanudación; `total` es el
    /// número de pistas en el alcance del run; `issues_found` cuenta las
    /// incidencias nuevas del run actual.
    AuditProgress {
        run_id: Uuid,
        processed: usize,
        total: usize,
        issues_found: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::{AppEvent, EventBus};
    use uuid::Uuid;

    #[tokio::test]
    async fn audit_progress_se_publica_y_serializa() -> Result<(), Box<dyn std::error::Error>> {
        let bus = EventBus::new(8);
        let mut rx = bus.subscribe();
        let run_id = Uuid::new_v4();
        bus.publish(AppEvent::AuditProgress {
            run_id,
            processed: 12,
            total: 340,
            issues_found: 3,
        });

        let received = rx.recv().await?;
        assert_eq!(
            received,
            AppEvent::AuditProgress {
                run_id,
                processed: 12,
                total: 340,
                issues_found: 3,
            }
        );

        // Round-trip serde (el frontend consume el evento como JSON).
        let json = serde_json::to_string(&received)?;
        assert!(json.contains("AuditProgress"));
        let back: AppEvent = serde_json::from_str(&json)?;
        assert_eq!(back, received);
        Ok(())
    }
}
