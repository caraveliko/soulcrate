pub mod error;
pub mod events;
pub mod models;
pub mod ports;

pub use error::{CoreError, CoreResult};
pub use events::{AppEvent, EventBus};
pub use models::{
    ActionApplyReport, ActionPreviewItem, ActionPreviewResponse, ActionRunRequest, Album,
    AlbumImportSpec, AlbumPage, AlbumQuery, AlbumSortField, AlbumWithTracks,
    ApplyMutationPlanRequest, ArtistPage, ArtistQuery, ArtistSortField, ArtistSummary,
    AudioFileMetadata, AudioFormat, AuditAlbumRow, AuditDeepCursor, AuditIssueFilter, AuditMode,
    AuditRun, AuditSeverity, AuditTrackRow, AutoTagApplyReport, AutoTagApplyRequest,
    AutoTagAssignment, AutoTagCandidateSummary, AutoTagPreviewItem, AutoTagPreviewRequest,
    AutoTagPreviewResponse, BackupPruneReport, BatchTagApplyReport, BatchTagInspection,
    BatchTagPatch, BatchTagPreview, BatchTagPreviewItem, CaseMode, ConversionJob,
    ConversionProfile, ConversionReport, ConvertApplyReport, ConvertMode, ConvertPreviewItem,
    ConvertPreviewResponse, ConvertRequest, CoverArtInfo, CoverArtOpReport, CueSheet, CueTrack,
    DEFAULT_PATH_TEMPLATE, DashboardDecade, DashboardTopTrack, DiscogsApplyReport,
    DiscogsApplyRequest, DiscogsRelease, DiscogsSearchQuery, DiscogsSearchResult, DiscogsTrack,
    DownloadRecord, DownloadStatus, DuplicateAlbumGroup, DuplicatePolicy, EditableTags, EntityKind,
    FacetCount, FavoriteKind, FavoriteSetRequest, FileHealthIssue, FormatCount, HealthAlbumRef,
    ImportOutcome, IncompleteAlbumInfo, IntegrityReport, IssueStatus, LibraryDashboard,
    LibraryFacets, LibraryHealthReport, LibraryRoot, LibrarySafetyState, LibraryWriteMode,
    LocalAlbumFingerprint, LocalTrackFingerprint, LossyDuplicateGroup, LossyToLosslessPolicy,
    MatchDecision, MatchScoreBreakdown, MovedFileReceipt, MutationFileRecord, MutationOperations,
    MutationPlanCreated, MutationPlanDetail, MutationPlanFilter, MutationPlanPage,
    MutationPlanRecord, MutationPlanSummary, MutationUndoReport, PathTemplateContext,
    PipelineConfig, PipelineOutcome, PlannedCreate, PlannedEdit, PlannedMove, PlayableTrack,
    PlaybackState, PlayerSnapshot, Playlist, PlaylistAddTracksRequest, PlaylistCreateRequest,
    PlaylistKind, PlaylistWithTracks, RatingSetRequest, ReorganizeApplyReport, ReorganizePreview,
    ReorganizePreviewItem, ReorganizeRequest, ReorganizeUndoReport, ReplayGainInfo, ReplayGainMode,
    ReviewQueueItem, ScanRun, ScanRunStatus, ScoredCandidate, SearchHit, SetBackupRetentionRequest,
    SetLibraryRootWriteRequest, SetLibraryWriteModeRequest, SortDirection, SoulseekChatMessage,
    SoulseekContact, SoulseekCredentials, SoulseekFileEntry, SoulseekRoom, SoulseekRoomMessage,
    SoulseekRoomSummary, SoulseekRoomUser, SoulseekSearchHit, SoulseekUpload, Tag, TagAction,
    TagDiff, TagFieldSummary, TagIssue, TagKind, Track, TrackListItem, TrackPage, TrackQuery,
    TrackSortField, TrackTagRecord, UndoReport, UploadStatus, UserDirectoryTree, YearCount,
    normalize_key, normalize_library_root,
};
pub use ports::{
    AudioConverter, AudioPlayer, AuditRepository, DiscogsClient, FileOrganizer, LibraryRepository,
    MetadataStore, ReleaseMatcher, SoulseekClient,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use uuid::Uuid;

    #[test]
    fn audio_format_lossless_classification() {
        assert!(AudioFormat::Flac.is_lossless());
        assert!(AudioFormat::Alac.is_lossless());
        assert!(AudioFormat::Wav.is_lossless());
        assert!(AudioFormat::Aiff.is_lossless());
        assert!(AudioFormat::WavPack.is_lossless());

        assert!(!AudioFormat::Mp3.is_lossless());
        assert!(!AudioFormat::Opus.is_lossless());
        assert!(!AudioFormat::Aac.is_lossless());
        assert!(!AudioFormat::OggVorbis.is_lossless());
    }

    #[test]
    fn normalize_key_strips_the_diacritics_and_editions() {
        assert_eq!(
            normalize_key("The Beatles", "Abbey Road (2019 Mix) [FLAC]"),
            "beatles::abbey road"
        );
        assert_eq!(normalize_key("Björk", "Homogénic"), "bjork::homogenic");
    }

    #[tokio::test]
    async fn event_bus_broadcasts_to_multiple_subscribers() {
        let bus = EventBus::new(16);
        let mut rx1 = bus.subscribe();
        let mut rx2 = bus.subscribe();

        let id = Uuid::new_v4();
        bus.publish(AppEvent::AlbumAdded {
            album_id: id,
            title: "Dummy".to_string(),
            artist: "Portishead".to_string(),
        });

        let ev1 = rx1.recv().await.unwrap();
        let ev2 = rx2.recv().await.unwrap();
        assert_eq!(ev1, ev2);
    }
}
