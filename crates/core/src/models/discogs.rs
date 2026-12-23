use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoTagPreviewRequest {
    #[serde(default)]
    pub album_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoTagCandidateSummary {
    pub release_id: u64,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    pub score: f32,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoTagPreviewItem {
    pub album_id: Uuid,
    pub album_artist: String,
    pub album_title: String,
    pub year: Option<i32>,
    pub best_score: Option<f32>,
    /// `auto_accept`, `needs_review` or `no_match`.
    pub status: String,
    pub candidates: Vec<AutoTagCandidateSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AutoTagPreviewResponse {
    pub items: Vec<AutoTagPreviewItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoTagAssignment {
    pub album_id: Uuid,
    pub release_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoTagApplyRequest {
    pub assignments: Vec<AutoTagAssignment>,
    #[serde(default)]
    pub embed_cover: bool,
    #[serde(default)]
    pub use_style_as_genre: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoTagApplyReport {
    pub applied_albums: usize,
    pub applied_files: usize,
    pub reindexed_dirs: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReviewQueueItem {
    pub id: Uuid,
    pub batch_id: String,
    pub staging_dir: String,
    pub detected_artist: Option<String>,
    pub detected_album: Option<String>,
    pub track_count: i32,
    pub best_score: f32,
    pub candidates_json: String,
    pub status: String,
    pub selected_release_id: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscogsSearchQuery {
    pub artist: String,
    pub album: String,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscogsSearchResult {
    pub release_id: u64,
    pub master_id: Option<u64>,
    pub title: String,
    pub year: Option<i32>,
    pub thumb_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscogsTrack {
    pub position: String,
    pub title: String,
    pub artist: Option<String>,
    pub composer: Option<String>,
    pub mix_artist: Option<String>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscogsRelease {
    pub release_id: u64,
    pub master_id: Option<u64>,
    pub artist: String,
    pub title: String,
    pub year: Option<i32>,
    pub genres: Vec<String>,
    pub styles: Vec<String>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub country: Option<String>,
    pub format: Option<String>,
    pub barcode: Option<String>,
    pub cover_url: Option<String>,
    #[serde(default)]
    pub cover_urls: Vec<String>,
    pub tracklist: Vec<DiscogsTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalTrackFingerprint {
    pub title: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAlbumFingerprint {
    pub artist: String,
    pub album: String,
    pub tracks: Vec<LocalTrackFingerprint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchScoreBreakdown {
    pub artist_score: f32,
    pub album_score: f32,
    pub track_count_score: f32,
    pub duration_score: f32,
    pub total: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoredCandidate {
    pub release: DiscogsRelease,
    pub breakdown: MatchScoreBreakdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MatchDecision {
    AutoAccept(Box<ScoredCandidate>),
    NeedsManualReview {
        best_score: f32,
        top_candidates: Vec<ScoredCandidate>,
    },
    NoMatches,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscogsApplyRequest {
    pub release_id: u64,
    pub file_paths: Vec<PathBuf>,
    pub embed_cover: bool,
    pub cover_url: Option<String>,
    pub use_style_as_genre: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscogsApplyReport {
    pub applied_files: usize,
    pub embedded_cover: bool,
    pub reindexed_dirs: usize,
    pub errors: Vec<String>,
}
