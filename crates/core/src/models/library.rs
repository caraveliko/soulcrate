use super::player::PlayableTrack;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Supported audio container/codec formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    Flac,
    Alac,
    Wav,
    Aiff,
    WavPack,
    Mp3,
    Opus,
    Aac,
    OggVorbis,
}

impl AudioFormat {
    /// Returns `true` if the format is lossless.
    #[must_use]
    pub const fn is_lossless(self) -> bool {
        matches!(
            self,
            Self::Flac | Self::Alac | Self::Wav | Self::Aiff | Self::WavPack
        )
    }

    /// Canonical uppercase display label used in templates and DB `albums.format`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flac => "FLAC",
            Self::Alac => "ALAC",
            Self::Wav => "WAV",
            Self::Aiff => "AIFF",
            Self::WavPack => "WV",
            Self::Mp3 => "MP3",
            Self::Opus => "OPUS",
            Self::Aac => "AAC",
            Self::OggVorbis => "OGG",
        }
    }

    /// Canonical lowercase codec identifier stored in `tracks.codec`.
    #[must_use]
    pub const fn codec_str(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Alac => "alac",
            Self::Wav => "wav",
            Self::Aiff => "aiff",
            Self::WavPack => "wv",
            Self::Mp3 => "mp3",
            Self::Opus => "opus",
            Self::Aac => "aac",
            Self::OggVorbis => "vorbis",
        }
    }

    /// Maps a file extension (case-insensitive, without leading dot) to `AudioFormat`.
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.trim().to_ascii_lowercase().as_str() {
            "flac" => Some(Self::Flac),
            "alac" => Some(Self::Alac),
            "wav" => Some(Self::Wav),
            "aiff" | "aif" => Some(Self::Aiff),
            "wv" => Some(Self::WavPack),
            "mp3" => Some(Self::Mp3),
            "opus" => Some(Self::Opus),
            "aac" | "m4a" => Some(Self::Aac),
            "ogg" | "oga" => Some(Self::OggVorbis),
            _ => None,
        }
    }

    /// Parses a stored format/codec string back into `AudioFormat`.
    #[must_use]
    pub fn from_stored(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "flac" => Some(Self::Flac),
            "alac" => Some(Self::Alac),
            "wav" => Some(Self::Wav),
            "aiff" => Some(Self::Aiff),
            "wv" | "wavpack" => Some(Self::WavPack),
            "mp3" => Some(Self::Mp3),
            "opus" => Some(Self::Opus),
            "aac" | "m4a" => Some(Self::Aac),
            "ogg" | "vorbis" => Some(Self::OggVorbis),
            _ => None,
        }
    }
}

/// Normalizes a library root path to its canonical string form (no trailing
/// path separators), matching the keys stored in `library_roots` and
/// `albums.root_path`.
#[must_use]
pub fn normalize_library_root(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        raw.into_owned()
    } else {
        trimmed.to_string()
    }
}

/// Normalizes `(album_artist, title)` into a canonical deduplication key.
///
/// Strips leading `"the "`, strips common bracketed/parenthesized edition tags
/// (e.g. `(remastered)`, `[flac]`, `(deluxe edition)`), folds basic Latin diacritics,
/// and removes non-alphanumeric characters.
#[must_use]
pub fn normalize_key(album_artist: &str, title: &str) -> String {
    let norm_artist = normalize_component(album_artist, true);
    let norm_title = normalize_component(title, false);
    format!("{norm_artist}::{norm_title}")
}

fn normalize_component(input: &str, strip_leading_the: bool) -> String {
    let folded = fold_latin_diacritics(input);
    let lower = folded.to_ascii_lowercase();
    let stripped_suffixes = strip_bracket_segments(&lower);
    let mut trimmed = stripped_suffixes.trim();
    if strip_leading_the && let Some(rest) = trimmed.strip_prefix("the ") {
        trimmed = rest.trim();
    }
    trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_bracket_segments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    for ch in s.chars() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            _ if paren_depth == 0 && bracket_depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn fold_latin_diacritics(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => {
                'a'
            }
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ø' => {
                'o'
            }
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            'ý' | 'ÿ' | 'Ý' => 'y',
            _ => c,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Album {
    pub id: Uuid,
    pub album_artist: String,
    pub title: String,
    pub normalized_key: String,
    pub year: Option<i32>,
    pub release_date: Option<String>,
    pub format: String,
    pub is_lossless: bool,
    pub total_discs: i32,
    pub total_tracks: i32,
    pub total_duration_ms: i64,
    pub root_path: String,
    pub cover_path: Option<String>,
    pub cover_hash: Option<String>,
    pub discogs_release_id: Option<i64>,
    pub discogs_master_id: Option<i64>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub match_score: Option<f32>,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub id: Uuid,
    pub album_id: Uuid,
    pub disc_number: i32,
    pub track_number: i32,
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
    pub file_path: String,
    pub file_size_bytes: i64,
    pub file_mtime_unix: i64,
    pub xxh3_hash: String,
    pub codec: String,
    pub is_lossless: bool,
    pub sample_rate_hz: i32,
    pub bit_depth: Option<i32>,
    pub bitrate_kbps: Option<i32>,
    pub channels: i32,
    pub has_cover_art: bool,
    pub rg_track_gain_db: Option<f32>,
    pub rg_track_peak: Option<f32>,
    pub rg_album_gain_db: Option<f32>,
    pub rg_album_peak: Option<f32>,
    pub play_count: i64,
    pub last_played_at: Option<DateTime<Utc>>,
    pub integrity_verified_at: Option<DateTime<Utc>>,
    /// Set when the file is no longer present on disk; the row is kept so
    /// playback stats and history survive until the file reappears.
    pub missing_at: Option<DateTime<Utc>>,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A configured filesystem root scanned into the music library.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LibraryRoot {
    pub root_path: String,
    pub label: Option<String>,
    pub scan_enabled: bool,
    /// Per-root write permission: mutations are only allowed under roots with
    /// this flag enabled (in addition to the global write mode).
    #[serde(default)]
    pub write_enabled: bool,
    pub last_scanned_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanRunStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl ScanRunStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub fn from_str_lossy(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "running" => Some(Self::Running),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

/// Observability record for a single library scan execution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScanRun {
    pub id: Uuid,
    pub root_path: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub status: ScanRunStatus,
    pub scanned_files: i64,
    pub unchanged_tracks: i64,
    pub indexed_tracks: i64,
    pub missing_tracks: i64,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TagKind {
    Genre,
    Style,
    Mood,
    Custom,
}

impl TagKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Genre => "genre",
            Self::Style => "style",
            Self::Mood => "mood",
            Self::Custom => "custom",
        }
    }

    #[must_use]
    pub fn from_str_lossy(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "genre" => Some(Self::Genre),
            "style" => Some(Self::Style),
            "mood" => Some(Self::Mood),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub kind: TagKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AlbumWithTracks {
    pub album: Album,
    pub tracks: Vec<Track>,
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchHit {
    pub track_id: Uuid,
    pub album_id: Uuid,
    pub artist: String,
    pub album_artist: String,
    pub album_title: String,
    pub track_title: String,
    pub tags_text: String,
    pub year: Option<i32>,
    pub format: String,
    pub rank: f64,
    /// FTS5 snippet with `⟪`/`⟫` markers around matched terms.
    #[serde(default)]
    pub snippet: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    #[default]
    Asc,
    Desc,
}

impl SortDirection {
    #[must_use]
    pub const fn as_sql(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AlbumSortField {
    #[default]
    Artist,
    Title,
    Year,
    AddedAt,
    Tracks,
    Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrackSortField {
    #[default]
    Title,
    Artist,
    Album,
    Year,
    AddedAt,
    Duration,
    PlayCount,
    Relevance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ArtistSortField {
    #[default]
    Name,
    Albums,
    Tracks,
    Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtistQuery {
    pub search: Option<String>,
    pub genre: Option<String>,
    pub sort: ArtistSortField,
    pub direction: SortDirection,
    pub limit: u32,
    pub offset: u32,
}

impl Default for ArtistQuery {
    fn default() -> Self {
        Self {
            search: None,
            genre: None,
            sort: ArtistSortField::Name,
            direction: SortDirection::Asc,
            limit: 100,
            offset: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistSummary {
    pub name: String,
    pub album_count: i64,
    pub track_count: i64,
    pub total_duration_ms: i64,
    pub first_year: Option<i32>,
    pub last_year: Option<i32>,
    pub sample_album_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistPage {
    pub items: Vec<ArtistSummary>,
    pub total: i64,
    pub limit: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlbumQuery {
    pub genre: Option<String>,
    pub artist: Option<String>,
    pub year_min: Option<i32>,
    pub year_max: Option<i32>,
    pub format: Option<String>,
    pub lossless: Option<bool>,
    #[serde(default)]
    pub favorites_only: bool,
    pub sort: AlbumSortField,
    pub direction: SortDirection,
    pub limit: u32,
    pub offset: u32,
}

impl Default for AlbumQuery {
    fn default() -> Self {
        Self {
            genre: None,
            artist: None,
            year_min: None,
            year_max: None,
            format: None,
            lossless: None,
            favorites_only: false,
            sort: AlbumSortField::Artist,
            direction: SortDirection::Asc,
            limit: 100,
            offset: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackQuery {
    pub genre: Option<String>,
    pub artist: Option<String>,
    pub album_id: Option<Uuid>,
    pub year_min: Option<i32>,
    pub year_max: Option<i32>,
    pub format: Option<String>,
    pub lossless: Option<bool>,
    pub search: Option<String>,
    #[serde(default)]
    pub favorites_only: bool,
    #[serde(default)]
    pub min_rating: Option<i32>,
    pub sort: TrackSortField,
    pub direction: SortDirection,
    pub limit: u32,
    pub offset: u32,
}

impl Default for TrackQuery {
    fn default() -> Self {
        Self {
            genre: None,
            artist: None,
            album_id: None,
            year_min: None,
            year_max: None,
            format: None,
            lossless: None,
            search: None,
            favorites_only: false,
            min_rating: None,
            sort: TrackSortField::Album,
            direction: SortDirection::Asc,
            limit: 100,
            offset: 0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplayGainInfo {
    pub track_gain_db: Option<f32>,
    pub track_peak: Option<f32>,
    pub album_gain_db: Option<f32>,
    pub album_peak: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlbumPage {
    pub items: Vec<Album>,
    pub total: i64,
    pub limit: u32,
    pub offset: u32,
}

/// Flattened track row enriched with its album context, used by paginated track listings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackListItem {
    pub id: Uuid,
    pub album_id: Uuid,
    pub disc_number: i32,
    pub track_number: i32,
    pub title: String,
    pub artist: String,
    pub album_title: String,
    pub album_artist: String,
    pub year: Option<i32>,
    pub duration_ms: i64,
    pub file_path: String,
    pub codec: String,
    pub format: String,
    pub is_lossless: bool,
    pub bitrate_kbps: Option<i32>,
    pub sample_rate_hz: i32,
    pub bit_depth: Option<i32>,
    pub channels: i32,
    pub play_count: i64,
    pub last_played_at: Option<DateTime<Utc>>,
    pub added_at: DateTime<Utc>,
    pub missing_at: Option<DateTime<Utc>>,
    pub rg_track_gain_db: Option<f32>,
    pub rg_track_peak: Option<f32>,
    pub rg_album_gain_db: Option<f32>,
    pub rg_album_peak: Option<f32>,
    /// Whether this track is marked as favorite.
    pub favorite: bool,
    /// 1..=5 star rating, if any.
    pub rating: Option<i32>,
    /// Present only when the listing came from an FTS search, with `⟪`/`⟫` markers.
    pub snippet: Option<String>,
}

impl TrackListItem {
    #[must_use]
    pub fn to_playable(&self) -> PlayableTrack {
        PlayableTrack {
            track_id: self.id,
            file_path: PathBuf::from(&self.file_path),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album_title.clone(),
            duration_ms: u64::try_from(self.duration_ms).unwrap_or(0),
            replay_gain: ReplayGainInfo {
                track_gain_db: self.rg_track_gain_db,
                track_peak: self.rg_track_peak,
                album_gain_db: self.rg_album_gain_db,
                album_peak: self.rg_album_peak,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackPage {
    pub items: Vec<TrackListItem>,
    pub total: i64,
    pub limit: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacetCount {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearCount {
    pub year: i32,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatCount {
    pub format: String,
    pub is_lossless: bool,
    pub count: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryFacets {
    pub genres: Vec<FacetCount>,
    pub years: Vec<YearCount>,
    pub formats: Vec<FormatCount>,
}

// --- Fase 3: salud de biblioteca, reorganización y auto-etiquetado masivo ---

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HealthAlbumRef {
    pub id: Uuid,
    pub album_artist: String,
    pub title: String,
    pub year: Option<i32>,
    pub format: String,
    pub is_lossless: bool,
    pub total_tracks: i32,
    pub root_path: String,
    pub cover_path: Option<String>,
    pub discogs_release_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FileHealthIssue {
    pub track_id: Uuid,
    pub album_id: Uuid,
    pub title: String,
    pub artist: String,
    pub album_title: String,
    pub album_artist: String,
    pub format: String,
    pub is_lossless: bool,
    pub file_path: String,
    pub missing_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DuplicateAlbumGroup {
    pub normalized_key: String,
    pub albums: Vec<HealthAlbumRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LossyDuplicateGroup {
    pub key: String,
    pub lossless: Vec<HealthAlbumRef>,
    pub lossy: Vec<HealthAlbumRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IncompleteAlbumInfo {
    pub album: HealthAlbumRef,
    /// Machine-readable codes: `missing_year`, `missing_cover`, `missing_genre`, `missing_discogs`.
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LibraryHealthReport {
    pub total_albums: i64,
    pub total_tracks: i64,
    pub total_missing_tracks: i64,
    pub total_duplicate_groups: i64,
    pub total_lossy_upgrade_groups: i64,
    pub total_incomplete_albums: i64,
    pub missing_tracks: Vec<FileHealthIssue>,
    pub duplicate_albums: Vec<DuplicateAlbumGroup>,
    pub lossy_upgrades: Vec<LossyDuplicateGroup>,
    pub incomplete_albums: Vec<IncompleteAlbumInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReorganizeRequest {
    pub root: PathBuf,
    pub path_template: String,
    #[serde(default)]
    pub album_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReorganizePreviewItem {
    pub track_id: Uuid,
    pub album_id: Uuid,
    pub title: String,
    pub current_path: PathBuf,
    pub new_path: PathBuf,
    pub changed: bool,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReorganizePreview {
    pub plan_id: Uuid,
    pub items: Vec<ReorganizePreviewItem>,
    pub changed_files: usize,
    pub conflicts: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReorganizeApplyReport {
    pub moved_files: usize,
    pub skipped_files: usize,
    pub updated_albums: usize,
    pub conflicts: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReorganizeUndoReport {
    pub restored_files: usize,
    pub updated_albums: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashboardDecade {
    pub decade: i32,
    pub albums: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashboardTopTrack {
    pub track_id: Uuid,
    pub title: String,
    pub artist: String,
    pub album_title: String,
    pub play_count: i64,
    pub last_played_at: Option<DateTime<Utc>>,
    pub duration_ms: i64,
    pub format: String,
    pub is_lossless: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LibraryDashboard {
    pub total_albums: i64,
    pub total_tracks: i64,
    pub total_duration_ms: i64,
    pub lossless_albums: i64,
    pub lossy_albums: i64,
    pub total_plays: i64,
    pub added_last_30_days: i64,
    pub recently_added: Vec<Album>,
    pub top_played: Vec<DashboardTopTrack>,
    pub decades: Vec<DashboardDecade>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioFileMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<i32>,
    pub track_number: Option<u32>,
    pub total_tracks: Option<u32>,
    pub disc_number: Option<u32>,
    pub total_discs: Option<u32>,
    pub genre: Option<String>,
    pub style: Option<String>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub country: Option<String>,
    pub discogs_release_id: Option<i64>,
    pub discogs_format: Option<String>,
    pub duration_ms: u64,
    pub sample_rate_hz: u32,
    pub bit_depth: Option<u8>,
    pub bitrate_kbps: Option<u32>,
    pub channels: u8,
    pub format: AudioFormat,
    pub replay_gain: ReplayGainInfo,
    pub has_cover_art: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EditableTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<i32>,
    pub track_number: Option<u32>,
    pub total_tracks: Option<u32>,
    pub disc_number: Option<u32>,
    pub total_discs: Option<u32>,
    pub genre: Option<String>,
    pub style: Option<String>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub country: Option<String>,
    pub discogs_release_id: Option<i64>,
    pub discogs_format: Option<String>,
    pub replay_gain: Option<ReplayGainInfo>,
}

pub const DEFAULT_PATH_TEMPLATE: &str =
    "{LibraryRoot}/{Genre}/{AlbumArtist}/{Year}. {Album}/{Track:02d} - {Title}.{ext}";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathTemplateContext {
    pub library_root: PathBuf,
    pub genre: String,
    pub album_artist: String,
    pub artist: String,
    pub year: Option<i32>,
    pub album: String,
    pub format: String,
    pub disc: u32,
    pub track: u32,
    pub title: String,
    pub ext: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicatePolicy {
    Skip,
    KeepBoth,
    ReplaceLossyWithLossless,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovedFileReceipt {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub bytes_written: u64,
    pub xxh3_hash: String,
    pub used_copy_fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlbumImportSpec {
    pub library_root: PathBuf,
    pub path_template: String,
    pub album_artist: String,
    pub album_title: String,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub release_date: Option<String>,
    pub discogs_release_id: Option<i64>,
    pub discogs_master_id: Option<i64>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub match_score: Option<f32>,
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportOutcome {
    Imported {
        album_id: Uuid,
        track_count: usize,
    },
    ReplacedLossy {
        old_album_id: Uuid,
        new_album_id: Uuid,
        track_count: usize,
    },
    SkippedDuplicate {
        existing_album_id: Uuid,
    },
}
