use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json};
use axum::routing::{get, post, put};
use axum::{Router, response::Response};
use serde::Serialize;

use crate::download_pipeline::DownloadPipelineService;
use soulcrate_core::{AudioPlayer, CoreError, DiscogsClient, EventBus};
use soulcrate_db::SqliteDb;
use soulcrate_library::{
    CoverCache, LibraryReorganizer, LibraryScanner, MutationManager, TagAudit, TagEditorService,
};
use soulcrate_soulseek::NativeSoulseekClient;
use soulcrate_tagger::AutoTagger;
use std::sync::Arc;
use tower_http::cors::CorsLayer;

mod converter;
mod library;
mod player;
mod playlists;
mod settings;
mod soulseek;
mod tags;

pub use converter::RunConversionRequest;
pub use library::{
    CoverQuery, GenreCount, LibraryRootRequest, RemoveLibraryRootRequest, ResolveReviewRequest,
    ScanRequest, SearchQuery,
};
pub use player::{EnqueueTracksRequest, PlayAlbumRequest, PlayTracksRequest, PlayerCommandRequest};
pub use soulseek::{
    SoulseekAwayRequest, SoulseekCancelUploadRequest, SoulseekChatQuery, SoulseekChatRequest,
    SoulseekContactRequest, SoulseekEnqueueRequest, SoulseekRoomHistoryQuery,
    SoulseekRoomMessageRequest, SoulseekRoomRequest, SoulseekSearchRequest, SoulseekSharesRequest,
    SoulseekStatusResponse, SoulseekUploadLimitRequest, SoulseekUploadsQuery,
};
pub use tags::{
    CoverExportRequest, CoverImportRequest, CoverInspectRequest, InspectTagsRequest,
    OpenTagDirRequest,
};

use converter::run_conversion;
use library::{
    add_library_root, autotag_apply, autotag_plan, autotag_preview, get_album, get_album_cover,
    get_library_dashboard, get_library_facets, get_library_health, get_library_safety, list_albums,
    list_genres, list_library_roots, list_mutation_plans, list_reviews, list_tracks, prune_backups,
    remove_library_root, reorganize_apply, reorganize_preview, reorganize_undo, resolve_review,
    scan_library, search_library, set_backup_retention, set_library_root_write,
    set_library_write_mode, undo_mutation_plan,
};
use player::{enqueue_tracks, play_album, play_tracks, player_command, player_status};
use playlists::{
    add_playlist_tracks, create_playlist, delete_playlist, get_playlist, list_playlists,
    remove_playlist_track, set_favorite, set_rating,
};
use settings::{get_tag_file_policies, get_ui_settings, save_ui_settings};
use soulseek::{
    list_downloads, soulseek_add_contact, soulseek_anti_leecher, soulseek_browse_user,
    soulseek_cancel_download, soulseek_cancel_upload, soulseek_chat_history, soulseek_connect,
    soulseek_disconnect, soulseek_enqueue_album, soulseek_join_room, soulseek_leave_room,
    soulseek_list_contacts, soulseek_list_rooms, soulseek_list_uploads,
    soulseek_process_staged_downloads, soulseek_refresh_contact, soulseek_refresh_room_directory,
    soulseek_remove_contact, soulseek_room_directory, soulseek_room_history, soulseek_room_search,
    soulseek_search, soulseek_search_results, soulseek_send_chat, soulseek_send_room_message,
    soulseek_set_away, soulseek_set_upload_limit, soulseek_status, soulseek_update_anti_leecher,
    soulseek_update_shares,
};
use tags::{
    tags_actions_apply, tags_actions_preview, tags_apply, tags_apply_preview, tags_convert_apply,
    tags_convert_preview, tags_cover_export, tags_cover_export_plan, tags_cover_import,
    tags_cover_import_plan, tags_cover_inspect, tags_cover_remove, tags_cover_remove_plan,
    tags_discogs_apply, tags_discogs_plan, tags_discogs_release, tags_discogs_search, tags_inspect,
    tags_open_dir, tags_undo,
};

#[derive(Clone)]
pub struct DaemonState {
    pub db: SqliteDb,
    pub player: Arc<dyn AudioPlayer>,
    pub scanner: Arc<LibraryScanner>,
    pub tag_editor: Arc<TagEditorService>,
    pub discogs: Arc<dyn DiscogsClient>,
    pub tagger: Arc<AutoTagger>,
    pub reorganizer: Arc<LibraryReorganizer>,
    pub soulseek: Arc<NativeSoulseekClient>,
    pub pipeline: Arc<DownloadPipelineService>,
    pub cover_cache: Arc<CoverCache>,
    pub mutations: Arc<MutationManager>,
    /// Auditoría de salud de tags (spec 2026-12-23). El handler de undo la usa
    /// para reconciliar incidencias tras deshacer un plan `tag_health`
    /// (lote N3); se construye igual que `UiState.audit` en la app desktop.
    pub audit: Arc<TagAudit>,
    pub bus: EventBus,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: String,
}

pub(super) struct ApiError(CoreError);

impl From<CoreError> for ApiError {
    fn from(value: CoreError) -> Self {
        Self(value)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self.0 {
            CoreError::NotFound(_) => StatusCode::NOT_FOUND,
            CoreError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            CoreError::PolicyViolation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (
            status,
            Json(ErrorResponse {
                error: self.0.to_string(),
            }),
        )
            .into_response()
    }
}

#[allow(clippy::too_many_lines)]
pub fn build_router(state: DaemonState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/library/search", get(search_library))
        .route("/api/library/albums", get(list_albums))
        .route("/api/library/tracks", get(list_tracks))
        .route("/api/library/facets", get(get_library_facets))
        .route("/api/library/health", get(get_library_health))
        .route("/api/library/dashboard", get(get_library_dashboard))
        .route(
            "/api/library/safety",
            get(get_library_safety).put(set_library_write_mode),
        )
        .route("/api/library/mutations", get(list_mutation_plans))
        .route("/api/library/mutations/{id}/undo", post(undo_mutation_plan))
        .route(
            "/api/library/safety/backup-retention",
            put(set_backup_retention),
        )
        .route("/api/library/safety/prune", post(prune_backups))
        .route("/api/library/roots/write", put(set_library_root_write))
        .route(
            "/api/library/playlists",
            get(list_playlists).post(create_playlist),
        )
        .route(
            "/api/library/playlists/{id}",
            get(get_playlist).delete(delete_playlist),
        )
        .route(
            "/api/library/playlists/{id}/tracks",
            post(add_playlist_tracks),
        )
        .route(
            "/api/library/playlists/{id}/tracks/{track_id}",
            axum::routing::delete(remove_playlist_track),
        )
        .route("/api/library/favorites", post(set_favorite))
        .route("/api/library/ratings", post(set_rating))
        .route("/api/library/reorganize/preview", post(reorganize_preview))
        .route("/api/library/reorganize/apply", post(reorganize_apply))
        .route("/api/library/reorganize/undo", post(reorganize_undo))
        .route("/api/library/autotag/preview", post(autotag_preview))
        .route("/api/library/autotag/plan", post(autotag_plan))
        .route("/api/library/autotag/apply", post(autotag_apply))
        .route("/api/library/genres", get(list_genres))
        .route(
            "/api/library/roots",
            get(list_library_roots)
                .post(add_library_root)
                .delete(remove_library_root),
        )
        .route("/api/library/albums/{id}", get(get_album))
        .route("/api/library/albums/{id}/cover", get(get_album_cover))
        .route("/api/library/scan", post(scan_library))
        .route("/api/tags/open-dir", post(tags_open_dir))
        .route("/api/tags/inspect", post(tags_inspect))
        .route("/api/tags/apply/preview", post(tags_apply_preview))
        .route("/api/tags/apply", post(tags_apply))
        .route("/api/tags/convert/preview", post(tags_convert_preview))
        .route("/api/tags/convert/apply", post(tags_convert_apply))
        .route("/api/tags/actions/preview", post(tags_actions_preview))
        .route("/api/tags/actions/apply", post(tags_actions_apply))
        .route("/api/tags/undo", post(tags_undo))
        .route("/api/tags/cover/inspect", post(tags_cover_inspect))
        .route(
            "/api/tags/cover/import/preview",
            post(tags_cover_import_plan),
        )
        .route("/api/tags/cover/import", post(tags_cover_import))
        .route(
            "/api/tags/cover/export/preview",
            post(tags_cover_export_plan),
        )
        .route("/api/tags/cover/export", post(tags_cover_export))
        .route(
            "/api/tags/cover/remove/preview",
            post(tags_cover_remove_plan),
        )
        .route("/api/tags/cover/remove", post(tags_cover_remove))
        .route("/api/tags/discogs/search", post(tags_discogs_search))
        .route("/api/tags/discogs/release/{id}", get(tags_discogs_release))
        .route("/api/tags/discogs/plan", post(tags_discogs_plan))
        .route("/api/tags/discogs/apply", post(tags_discogs_apply))
        .route("/api/player/status", get(player_status))
        .route("/api/player/command", post(player_command))
        .route("/api/player/play-album", post(play_album))
        .route("/api/player/play-tracks", post(play_tracks))
        .route("/api/player/enqueue", post(enqueue_tracks))
        .route("/api/reviews", get(list_reviews))
        .route("/api/reviews/{id}/resolve", post(resolve_review))
        .route("/api/downloads", get(list_downloads))
        .route("/api/soulseek/connect", post(soulseek_connect))
        .route("/api/soulseek/disconnect", post(soulseek_disconnect))
        .route("/api/soulseek/status", get(soulseek_status))
        .route("/api/soulseek/shares", post(soulseek_update_shares))
        .route("/api/soulseek/search", post(soulseek_search))
        .route("/api/soulseek/search/{id}", get(soulseek_search_results))
        .route("/api/soulseek/download", post(soulseek_enqueue_album))
        .route(
            "/api/soulseek/downloads/{id}/cancel",
            post(soulseek_cancel_download),
        )
        .route(
            "/api/soulseek/downloads/process",
            post(soulseek_process_staged_downloads),
        )
        .route(
            "/api/soulseek/contacts",
            get(soulseek_list_contacts).post(soulseek_add_contact),
        )
        .route(
            "/api/soulseek/contacts/{username}",
            axum::routing::delete(soulseek_remove_contact),
        )
        .route(
            "/api/soulseek/contacts/{username}/refresh",
            post(soulseek_refresh_contact),
        )
        .route(
            "/api/soulseek/chat/{username}",
            get(soulseek_chat_history).post(soulseek_send_chat),
        )
        .route("/api/soulseek/away", post(soulseek_set_away))
        .route(
            "/api/soulseek/anti-leecher",
            get(soulseek_anti_leecher).put(soulseek_update_anti_leecher),
        )
        .route(
            "/api/soulseek/users/{username}/browse",
            get(soulseek_browse_user),
        )
        .route("/api/soulseek/uploads", get(soulseek_list_uploads))
        .route("/api/soulseek/uploads/cancel", post(soulseek_cancel_upload))
        .route(
            "/api/soulseek/uploads/limit",
            post(soulseek_set_upload_limit),
        )
        .route(
            "/api/soulseek/rooms",
            get(soulseek_list_rooms).post(soulseek_join_room),
        )
        .route(
            "/api/soulseek/rooms/{room}",
            axum::routing::delete(soulseek_leave_room),
        )
        .route(
            "/api/soulseek/rooms/{room}/messages",
            get(soulseek_room_history).post(soulseek_send_room_message),
        )
        .route(
            "/api/soulseek/rooms/{room}/search",
            post(soulseek_room_search),
        )
        .route("/api/soulseek/room-directory", get(soulseek_room_directory))
        .route(
            "/api/soulseek/room-directory/refresh",
            post(soulseek_refresh_room_directory),
        )
        .route("/api/converter/run", post(run_conversion))
        .route("/api/settings", get(get_ui_settings).put(save_ui_settings))
        .route("/api/settings/policies", get(get_tag_file_policies))
        .route("/ws/events", get(ws_events))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok", "service": "soulcrate-daemon" }))
}

async fn ws_events(ws: WebSocketUpgrade, State(state): State<DaemonState>) -> Response {
    ws.on_upgrade(move |socket| handle_ws_client(socket, state.bus))
}

async fn handle_ws_client(mut socket: WebSocket, bus: EventBus) {
    let mut rx = bus.subscribe();
    while let Ok(event) = rx.recv().await {
        let Ok(json) = serde_json::to_string(&event) else {
            continue;
        };
        if socket.send(Message::Text(json.into())).await.is_err() {
            break;
        }
    }
}
