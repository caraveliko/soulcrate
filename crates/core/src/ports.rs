use crate::error::CoreResult;
use crate::models::{
    Album, AlbumImportSpec, AlbumWithTracks, AudioFileMetadata, AuditAlbumRow, AuditIssueFilter,
    AuditRun, AuditTrackRow, ConversionJob, ConversionReport, DiscogsRelease, DiscogsSearchQuery,
    DiscogsSearchResult, DuplicatePolicy, EditableTags, ImportOutcome, IntegrityReport,
    IssueStatus, LibraryRoot, LocalAlbumFingerprint, MatchDecision, MatchScoreBreakdown,
    MovedFileReceipt, MutationFileRecord, MutationPlanFilter, MutationPlanRecord,
    MutationPlanSummary, PathTemplateContext, PlayableTrack, PlayerSnapshot, ReplayGainMode,
    ScanRun, SearchHit, SoulseekChatMessage, SoulseekContact, SoulseekCredentials, SoulseekRoom,
    SoulseekRoomMessage, SoulseekRoomSummary, SoulseekUpload, Tag, TagIssue, Track,
    UserDirectoryTree,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// 1. Library persistence, FTS5 search, and duplicate detection.
#[async_trait]
pub trait LibraryRepository: Send + Sync {
    async fn upsert_album(&self, album: &Album, tracks: &[Track], tags: &[Tag]) -> CoreResult<()>;
    async fn get_album(&self, album_id: Uuid) -> CoreResult<Option<AlbumWithTracks>>;
    async fn delete_album(&self, album_id: Uuid) -> CoreResult<()>;
    async fn search_fts(&self, query: &str, limit: u32, offset: u32) -> CoreResult<Vec<SearchHit>>;
    async fn find_duplicates(
        &self,
        normalized_key: &str,
        discogs_master_id: Option<i64>,
    ) -> CoreResult<Vec<Album>>;
    async fn find_track_by_hash(&self, xxh3_hash: &str) -> CoreResult<Option<Track>>;
    async fn has_album_root(&self, root_path: &str) -> CoreResult<bool>;

    // --- Incremental scanning support ---

    /// All tracks whose album root lives at or underneath `root_path` (including missing ones).
    async fn list_tracks_under_root(&self, root_path: &str) -> CoreResult<Vec<Track>>;
    /// All albums whose `root_path` is `root_path` itself or a descendant of it.
    async fn list_albums_under_root(&self, root_path: &str) -> CoreResult<Vec<Album>>;
    /// Existing tags for every album rooted at/under `root_path`, keyed by album id.
    async fn list_album_tags_under_root(
        &self,
        root_path: &str,
    ) -> CoreResult<HashMap<Uuid, Vec<Tag>>>;
    /// Marks tracks as missing (`missing_at = now`) if they were not already missing.
    async fn mark_tracks_missing(&self, track_ids: &[Uuid]) -> CoreResult<usize>;
    /// Deletes albums under `root_path` that have no track rows left (e.g. fully moved away).
    async fn delete_empty_albums_under_root(&self, root_path: &str) -> CoreResult<usize>;

    // --- Scan runs & library roots ---

    async fn begin_scan_run(
        &self,
        run_id: Uuid,
        root_path: &str,
        started_at: DateTime<Utc>,
    ) -> CoreResult<()>;
    async fn finish_scan_run(&self, run: &ScanRun) -> CoreResult<()>;
    async fn list_scan_runs(&self, root_path: Option<&str>, limit: u32)
    -> CoreResult<Vec<ScanRun>>;
    async fn touch_library_root(
        &self,
        root_path: &str,
        scanned_at: DateTime<Utc>,
    ) -> CoreResult<()>;
    async fn upsert_library_root(&self, root: &LibraryRoot) -> CoreResult<()>;
    async fn list_library_roots(&self) -> CoreResult<Vec<LibraryRoot>>;
    async fn set_library_root_write_enabled(
        &self,
        root_path: &str,
        enabled: bool,
    ) -> CoreResult<()>;
    async fn delete_library_root(&self, root_path: &str) -> CoreResult<()>;

    // --- Personal library: playback stats & persisted queue ---

    /// Increments `play_count`, updates `last_played_at` and appends play history.
    async fn record_play(&self, track_id: Uuid) -> CoreResult<()>;
    /// Replaces the persisted player queue with `track_ids` and a queue index.
    async fn save_player_queue(&self, track_ids: &[Uuid], queue_index: usize) -> CoreResult<()>;
    /// Updates only the persisted queue index (e.g. on track changes).
    async fn save_queue_index(&self, queue_index: usize) -> CoreResult<()>;
    /// Returns the persisted queue track ids (present tracks only) and queue index.
    async fn load_player_queue(&self) -> CoreResult<(Vec<Uuid>, usize)>;
    /// Builds playable tracks for `track_ids` preserving the given order.
    async fn queued_playables(&self, track_ids: &[Uuid]) -> CoreResult<Vec<PlayableTrack>>;

    // --- Library safety: settings, mutation plans and audit journal ---

    async fn get_app_setting(&self, key: &str) -> CoreResult<Option<String>>;
    async fn set_app_setting(&self, key: &str, value: &str) -> CoreResult<()>;
    async fn insert_mutation_plan(
        &self,
        plan: &MutationPlanRecord,
        files: &[MutationFileRecord],
    ) -> CoreResult<()>;
    async fn get_mutation_plan(
        &self,
        plan_id: Uuid,
    ) -> CoreResult<Option<(MutationPlanRecord, Vec<MutationFileRecord>)>>;
    async fn list_mutation_plans(&self, limit: u32) -> CoreResult<Vec<MutationPlanRecord>>;
    async fn list_mutation_plans_page(
        &self,
        filter: &MutationPlanFilter,
    ) -> CoreResult<Vec<MutationPlanSummary>>;
    async fn count_mutation_plans(
        &self,
        kind: Option<&str>,
        status: Option<&str>,
    ) -> CoreResult<i64>;
    async fn update_mutation_plan_status(&self, plan_id: Uuid, status: &str) -> CoreResult<()>;
    async fn save_mutation_file(&self, file: &MutationFileRecord) -> CoreResult<()>;
}

/// 2. Audio metadata and cover art store (implemented with `lofty`).
pub trait MetadataStore: Send + Sync {
    fn read_track_metadata(&self, path: &Path) -> CoreResult<AudioFileMetadata>;
    fn write_track_metadata(&self, path: &Path, tags: &EditableTags) -> CoreResult<()>;
    fn embed_cover_art(&self, path: &Path, image_bytes: &[u8], mime: &str) -> CoreResult<()>;
    fn read_extended_tags(&self, path: &Path) -> CoreResult<BTreeMap<String, Vec<String>>>;
    fn apply_tag_patch(
        &self,
        path: &Path,
        set_fields: &BTreeMap<String, String>,
        remove_fields: &[String],
    ) -> CoreResult<()>;
    fn read_cover_art(&self, path: &Path) -> CoreResult<Option<(Vec<u8>, String)>>;
    fn remove_cover_art(&self, path: &Path) -> CoreResult<()>;
}

/// 3. Physical disk organization, path templates, and atomic cross-device move.
#[async_trait]
pub trait FileOrganizer: Send + Sync {
    fn render_track_path(&self, template: &str, ctx: &PathTemplateContext) -> CoreResult<PathBuf>;
    async fn atomic_move(&self, src: &Path, dst: &Path) -> CoreResult<MovedFileReceipt>;
    async fn import_album(
        &self,
        staging_dir: &Path,
        metadata: &AlbumImportSpec,
        policy: DuplicatePolicy,
    ) -> CoreResult<ImportOutcome>;
}

/// 4. Native audio player (`symphonia` + `cpal` + `ringbuf` + `souvlaki`).
#[async_trait]
pub trait AudioPlayer: Send + Sync {
    async fn set_queue(&self, tracks: Vec<PlayableTrack>, start_index: usize) -> CoreResult<()>;
    /// Appends tracks to the queue (`play_next == false`) or inserts them right
    /// after the current track (`play_next == true`).
    async fn enqueue(&self, tracks: Vec<PlayableTrack>, play_next: bool) -> CoreResult<()>;
    async fn play(&self) -> CoreResult<()>;
    async fn pause(&self) -> CoreResult<()>;
    async fn stop(&self) -> CoreResult<()>;
    async fn next(&self) -> CoreResult<()>;
    async fn previous(&self) -> CoreResult<()>;
    async fn seek(&self, position_ms: u64) -> CoreResult<()>;
    async fn set_volume(&self, volume: f32) -> CoreResult<()>;
    async fn set_muted(&self, muted: bool) -> CoreResult<()>;
    async fn set_replay_gain_mode(&self, mode: ReplayGainMode) -> CoreResult<()>;
    fn snapshot(&self) -> PlayerSnapshot;
}

/// 5. Multiformat audio converter and FLAC+CUE splitter (`FFmpeg`).
#[async_trait]
pub trait AudioConverter: Send + Sync {
    async fn convert_batch(
        &self,
        job: ConversionJob,
        cancel: CancellationToken,
    ) -> CoreResult<ConversionReport>;
    async fn split_flac_cue(
        &self,
        flac_path: &Path,
        cue_path: &Path,
        output_dir: &Path,
        cancel: CancellationToken,
    ) -> CoreResult<Vec<PathBuf>>;
    async fn verify_flac_integrity(&self, path: &Path) -> CoreResult<IntegrityReport>;
}

/// 6. Discogs API v2 client (`reqwest` + `governor` + SQLite cache).
#[async_trait]
pub trait DiscogsClient: Send + Sync {
    async fn search_releases(
        &self,
        query: &DiscogsSearchQuery,
    ) -> CoreResult<Vec<DiscogsSearchResult>>;
    async fn get_release(&self, release_id: u64) -> CoreResult<DiscogsRelease>;
    async fn download_cover(&self, url: &str) -> CoreResult<(Vec<u8>, String)>;
}

/// 7. Deterministic release scoring engine (`strsim` + duration deviation ±3s).
pub trait ReleaseMatcher: Send + Sync {
    fn score_candidate(
        &self,
        local: &LocalAlbumFingerprint,
        candidate: &DiscogsRelease,
    ) -> MatchScoreBreakdown;
    fn rank_candidates(
        &self,
        local: &LocalAlbumFingerprint,
        candidates: &[DiscogsRelease],
    ) -> MatchDecision;
}

/// 8. Native Soulseek P2P client (`tokio::net` + `bytes`).
#[async_trait]
pub trait SoulseekClient: Send + Sync {
    async fn connect(
        &self,
        creds: SoulseekCredentials,
        cancel: CancellationToken,
    ) -> CoreResult<()>;
    async fn disconnect(&self) -> CoreResult<()>;
    async fn search(&self, query: &str) -> CoreResult<Uuid>;
    async fn room_search(&self, room: &str, query: &str) -> CoreResult<Uuid>;
    async fn browse_user(&self, username: &str) -> CoreResult<UserDirectoryTree>;
    async fn enqueue_download(
        &self,
        username: &str,
        remote_path: &str,
        batch_id: Option<String>,
    ) -> CoreResult<Uuid>;
    async fn cancel_download(&self, download_id: Uuid) -> CoreResult<()>;
    async fn update_shared_index(&self, shared_dirs: &[PathBuf]) -> CoreResult<usize>;

    // --- Added users (notify list) ---
    async fn add_contact(&self, username: &str) -> CoreResult<SoulseekContact>;
    async fn remove_contact(&self, username: &str) -> CoreResult<()>;
    async fn list_contacts(&self) -> CoreResult<Vec<SoulseekContact>>;
    async fn refresh_contact(&self, username: &str) -> CoreResult<()>;

    // --- Private chat ---
    async fn send_private_message(
        &self,
        username: &str,
        message: &str,
    ) -> CoreResult<SoulseekChatMessage>;
    async fn chat_history(
        &self,
        username: &str,
        limit: u32,
    ) -> CoreResult<Vec<SoulseekChatMessage>>;

    /// Sets our own Soulseek status (`away = false` -> online).
    async fn set_away(&self, away: bool) -> CoreResult<()>;

    // --- Upload server control & history ---
    /// Cancels an in-progress or queued upload. Returns `true` if one was cancelled.
    async fn cancel_upload(&self, username: &str, remote_path: &str) -> CoreResult<bool>;
    async fn list_uploads(&self, limit: u32) -> CoreResult<Vec<SoulseekUpload>>;
    /// Sets the global upload bandwidth cap in bytes per second (`None` = unlimited).
    async fn set_upload_limit_bps(&self, limit_bps: Option<u64>) -> CoreResult<()>;

    // --- Chat rooms ---
    async fn join_room(&self, room: &str) -> CoreResult<()>;
    async fn leave_room(&self, room: &str) -> CoreResult<()>;
    async fn send_room_message(&self, room: &str, message: &str)
    -> CoreResult<SoulseekRoomMessage>;
    async fn room_history(&self, room: &str, limit: u32) -> CoreResult<Vec<SoulseekRoomMessage>>;
    async fn list_rooms(&self) -> CoreResult<Vec<SoulseekRoom>>;
    async fn list_room_directory(&self) -> CoreResult<Vec<SoulseekRoomSummary>>;
    async fn refresh_room_directory(&self) -> CoreResult<()>;
}

/// 9. Persistencia de la auditoría de salud de tags (spec 2026-12-23).
#[async_trait]
pub trait AuditRepository: Send + Sync {
    async fn audit_track_rows(&self) -> CoreResult<Vec<AuditTrackRow>>;
    /// Página de pistas ordenada por `id` (UUID v4 TEXT: orden lexicográfico
    /// estable) para el audit profundo incremental (lote E, spec §2.2).
    /// `root_path` filtra a los álbumes cuya raíz es esa ruta o descendiente
    /// (`None` = toda la biblioteca); `after_id` es el cursor de reanudación
    /// (`id > after_id`); `limit` fija el tamaño del lote.
    async fn audit_track_rows_page(
        &self,
        root_path: Option<&str>,
        after_id: Option<Uuid>,
        limit: u32,
    ) -> CoreResult<Vec<AuditTrackRow>>;
    /// Número total de pistas bajo `root_path` (`None` = toda la biblioteca);
    /// denominador del evento `AuditProgress`.
    async fn count_audit_track_rows(&self, root_path: Option<&str>) -> CoreResult<i64>;
    async fn audit_album_rows(&self) -> CoreResult<Vec<AuditAlbumRow>>;
    /// Inserta por fingerprint; si ya existe y estaba `resolved`, la reabre.
    /// Devuelve true si la incidencia es nueva (insert).
    async fn upsert_issue(&self, issue: &TagIssue) -> CoreResult<bool>;
    /// (id, fingerprint) de las incidencias `open` de una regla.
    async fn open_fingerprints(&self, rule_id: &str) -> CoreResult<Vec<(Uuid, String)>>;
    async fn resolve_issues(&self, ids: &[Uuid]) -> CoreResult<()>;
    async fn list_issues(&self, filter: &AuditIssueFilter) -> CoreResult<Vec<TagIssue>>;
    async fn get_issues(&self, ids: &[Uuid]) -> CoreResult<Vec<TagIssue>>;
    async fn set_issue_status(
        &self,
        id: Uuid,
        status: IssueStatus,
        reason: Option<&str>,
    ) -> CoreResult<()>;
    async fn create_audit_run(&self, run: &AuditRun) -> CoreResult<()>;
    async fn update_audit_run(&self, run: &AuditRun) -> CoreResult<()>;
    async fn get_audit_run(&self, id: Uuid) -> CoreResult<AuditRun>;
    /// `cursor_json` del último run deep finalizado o pausado (para reanudar).
    async fn latest_deep_cursor(&self) -> CoreResult<Option<String>>;
    async fn save_proposal(
        &self,
        id: Uuid,
        issue_ids: &[Uuid],
        patches_json: &str,
    ) -> CoreResult<()>;
    async fn load_proposal(&self, id: Uuid) -> CoreResult<(Vec<Uuid>, String)>;
}
