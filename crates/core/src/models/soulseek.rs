use super::converter::{ConversionProfile, LossyToLosslessPolicy};
use super::library::{DuplicatePolicy, ImportOutcome};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Queued,
    Connecting,
    Downloading,
    Paused,
    Staging,
    Splitting,
    Matching,
    NeedsReview,
    Converting,
    Importing,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Connecting => "connecting",
            Self::Downloading => "downloading",
            Self::Paused => "paused",
            Self::Staging => "staging",
            Self::Splitting => "splitting",
            Self::Matching => "matching",
            Self::NeedsReview => "needs_review",
            Self::Converting => "converting",
            Self::Importing => "importing",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub fn from_str_lossy(value: &str) -> Option<Self> {
        match value.trim() {
            "queued" => Some(Self::Queued),
            "connecting" => Some(Self::Connecting),
            "downloading" => Some(Self::Downloading),
            "paused" => Some(Self::Paused),
            "staging" => Some(Self::Staging),
            "splitting" => Some(Self::Splitting),
            "matching" => Some(Self::Matching),
            "needs_review" => Some(Self::NeedsReview),
            "converting" => Some(Self::Converting),
            "importing" => Some(Self::Importing),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DownloadRecord {
    pub id: Uuid,
    pub batch_id: Option<String>,
    pub soulseek_username: String,
    pub remote_path: String,
    pub staging_path: Option<String>,
    pub total_bytes: i64,
    pub downloaded_bytes: i64,
    pub resume_offset_bytes: i64,
    pub status: DownloadStatus,
    pub priority: i32,
    pub retry_count: i32,
    pub max_retries: i32,
    pub next_retry_at: Option<DateTime<Utc>>,
    pub error_message: Option<String>,
    pub conversion_profile: Option<String>,
    pub album_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekCredentials {
    pub server_addr: String,
    pub username: String,
    pub password: String,
    pub listen_port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UploadStatus {
    Queued,
    Requesting,
    Uploading,
    Completed,
    Denied,
    Failed,
    Cancelled,
}

impl UploadStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Requesting => "requesting",
            Self::Uploading => "uploading",
            Self::Completed => "completed",
            Self::Denied => "denied",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub fn from_str_lossy(value: &str) -> Option<Self> {
        match value.trim() {
            "queued" => Some(Self::Queued),
            "requesting" => Some(Self::Requesting),
            "uploading" => Some(Self::Uploading),
            "completed" => Some(Self::Completed),
            "denied" => Some(Self::Denied),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

/// A user in the local added-users (notify) list, with its last known presence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekContact {
    pub username: String,
    /// Soulseek user status: `0` offline, `1` away, `2` online.
    pub status: u32,
    pub privileged: bool,
    pub avg_speed_bps: u32,
    pub shared_files: u32,
    pub shared_folders: u32,
    pub added_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
}

impl SoulseekContact {
    #[must_use]
    pub const fn is_online(&self) -> bool {
        self.status == 2
    }

    #[must_use]
    pub const fn is_away(&self) -> bool {
        self.status == 1
    }
}

/// A persisted private chat message with a Soulseek user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekChatMessage {
    pub id: i64,
    pub username: String,
    /// `"in"` for incoming messages, `"out"` for messages sent by us.
    pub direction: String,
    pub message: String,
    pub timestamp: DateTime<Utc>,
}

/// A persisted upload served (or attempted) to a peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekUpload {
    pub id: i64,
    pub username: String,
    pub remote_path: String,
    pub total_bytes: u64,
    pub uploaded_bytes: u64,
    pub status: UploadStatus,
    pub error_message: Option<String>,
    pub started_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A user inside a Soulseek chat room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekRoomUser {
    pub username: String,
    /// `0` offline, `1` away, `2` online.
    pub status: u32,
    pub upload_speed: u32,
    pub shared_files: u32,
    pub shared_folders: u32,
    pub slots_full: bool,
    pub country_code: String,
}

/// A joined Soulseek chat room with its user list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekRoom {
    pub name: String,
    pub owner: Option<String>,
    pub operators: Vec<String>,
    pub users: Vec<SoulseekRoomUser>,
}

/// A persisted message exchanged in a Soulseek chat room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekRoomMessage {
    pub id: i64,
    pub room: String,
    pub username: String,
    pub message: String,
    pub from_self: bool,
    pub timestamp: DateTime<Utc>,
}

/// Entry of the public chat-room directory served by the Soulseek server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekRoomSummary {
    pub name: String,
    pub users: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekFileEntry {
    pub path: String,
    pub size_bytes: u64,
    pub extension: String,
    pub bitrate_kbps: Option<u32>,
    pub duration_secs: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoulseekSearchHit {
    pub username: String,
    pub free_slots: bool,
    pub avg_speed_bps: u32,
    pub queue_length: u32,
    pub files: Vec<SoulseekFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserDirectoryTree {
    pub username: String,
    pub files: Vec<SoulseekFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineConfig {
    pub library_root: PathBuf,
    pub path_template: String,
    pub duplicate_policy: DuplicatePolicy,
    pub conversion_profile: Option<ConversionProfile>,
    pub lossy_to_lossless_policy: LossyToLosslessPolicy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PipelineOutcome {
    Imported(ImportOutcome),
    NeedsReview { batch_id: String, best_score: f32 },
    NoMatches,
}
