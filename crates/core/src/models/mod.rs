mod audit;
mod converter;
mod discogs;
mod library;
mod mutations;
mod player;
mod playlists;
mod soulseek;
mod tags;

pub use audit::{
    AuditAlbumRow, AuditDeepCursor, AuditIssueFilter, AuditMode, AuditRun, AuditSeverity,
    AuditTrackRow, EntityKind, IssueStatus, TagIssue,
};
pub use converter::{
    ConversionJob, ConversionProfile, ConversionReport, CueSheet, CueTrack, IntegrityReport,
    LossyToLosslessPolicy,
};
pub use discogs::{
    AutoTagApplyReport, AutoTagApplyRequest, AutoTagAssignment, AutoTagCandidateSummary,
    AutoTagPreviewItem, AutoTagPreviewRequest, AutoTagPreviewResponse, DiscogsApplyReport,
    DiscogsApplyRequest, DiscogsRelease, DiscogsSearchQuery, DiscogsSearchResult, DiscogsTrack,
    LocalAlbumFingerprint, LocalTrackFingerprint, MatchDecision, MatchScoreBreakdown,
    ReviewQueueItem, ScoredCandidate,
};
pub use library::{
    Album, AlbumImportSpec, AlbumPage, AlbumQuery, AlbumSortField, AlbumWithTracks, ArtistPage,
    ArtistQuery, ArtistSortField, ArtistSummary, AudioFileMetadata, AudioFormat,
    DEFAULT_PATH_TEMPLATE, DashboardDecade, DashboardTopTrack, DuplicateAlbumGroup,
    DuplicatePolicy, EditableTags, FacetCount, FileHealthIssue, FormatCount, HealthAlbumRef,
    ImportOutcome, IncompleteAlbumInfo, LibraryDashboard, LibraryFacets, LibraryHealthReport,
    LibraryRoot, LossyDuplicateGroup, MovedFileReceipt, PathTemplateContext, ReorganizeApplyReport,
    ReorganizePreview, ReorganizePreviewItem, ReorganizeRequest, ReorganizeUndoReport,
    ReplayGainInfo, ScanRun, ScanRunStatus, SearchHit, SortDirection, Tag, TagKind, Track,
    TrackListItem, TrackPage, TrackQuery, TrackSortField, YearCount, normalize_key,
    normalize_library_root,
};
pub use mutations::{
    ApplyMutationPlanRequest, BackupPruneReport, LibrarySafetyState, LibraryWriteMode,
    MutationFileRecord, MutationOperations, MutationPlanCreated, MutationPlanDetail,
    MutationPlanFilter, MutationPlanPage, MutationPlanRecord, MutationPlanSummary,
    MutationUndoReport, PlannedCreate, PlannedEdit, PlannedMove, SetBackupRetentionRequest,
    SetLibraryRootWriteRequest, SetLibraryWriteModeRequest,
};
pub use player::{PlayableTrack, PlaybackState, PlayerSnapshot, ReplayGainMode};
pub use playlists::{
    FavoriteKind, FavoriteSetRequest, Playlist, PlaylistAddTracksRequest, PlaylistCreateRequest,
    PlaylistKind, PlaylistWithTracks, RatingSetRequest,
};
pub use soulseek::{
    DownloadRecord, DownloadStatus, PipelineConfig, PipelineOutcome, SoulseekChatMessage,
    SoulseekContact, SoulseekCredentials, SoulseekFileEntry, SoulseekRoom, SoulseekRoomMessage,
    SoulseekRoomSummary, SoulseekRoomUser, SoulseekSearchHit, SoulseekUpload, UploadStatus,
    UserDirectoryTree,
};
pub use tags::{
    ActionApplyReport, ActionPreviewItem, ActionPreviewResponse, ActionRunRequest,
    BatchTagApplyReport, BatchTagInspection, BatchTagPatch, BatchTagPreview, BatchTagPreviewItem,
    CaseMode, ConvertApplyReport, ConvertMode, ConvertPreviewItem, ConvertPreviewResponse,
    ConvertRequest, CoverArtInfo, CoverArtOpReport, TagAction, TagDiff, TagFieldSummary,
    TrackTagRecord, UndoReport,
};
