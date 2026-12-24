use serde::Serialize;
use soulcrate_core::{AudioPlayer, DiscogsClient, EventBus, LibraryRepository, MetadataStore};
use soulcrate_daemon::DownloadPipelineService;
use soulcrate_db::SqliteDb;
use soulcrate_library::{
    CoverCache, LibraryReorganizer, LibraryScanner, LoftyMetadataStore, MutationManager, TagAudit,
    TagEditorService, restore_player_queue, spawn_play_tracker,
};
use soulcrate_player::NativeAudioPlayer;
use soulcrate_soulseek::NativeSoulseekClient;
use soulcrate_tagger::{AutoTagger, DefaultReleaseMatcher, DiscogsConfig, DiscogsHttpClient};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Serialize)]
pub(crate) struct GenreCount {
    name: String,
    count: i64,
}

#[derive(Debug, Serialize)]
pub(crate) struct SoulseekStatusResponse {
    connected: bool,
    listen_port: Option<u16>,
    upload_limit_bps: Option<u64>,
    shared_dirs: Vec<String>,
    away: bool,
}

pub struct UiState {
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
    pub bus: EventBus,
    pub audit: Arc<TagAudit>,
    pub deep_cancel: Arc<Mutex<Option<CancellationToken>>>,
}

mod commands;
mod covers;

/// Launches the Tauri v2 desktop application.
///
/// # Panics
/// Panics if Tauri fails to initialize the desktop runtime.
#[allow(clippy::expect_used, clippy::too_many_lines)]
pub fn run() {
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("soulcrate-cover", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let uri = request.uri().clone();
            let path = uri.path().to_string();
            let query = uri.query().map(str::to_string);
            tauri::async_runtime::spawn(async move {
                let state = app.state::<UiState>();
                let size = covers::parse_size_param(query.as_deref());
                let image = if let Some(id_str) = path.strip_prefix("/album/") {
                    let clean = id_str.trim_matches('/');
                    match uuid::Uuid::parse_str(clean) {
                        Ok(album_id) => {
                            covers::resolve_album_cover(
                                &state.db,
                                &state.cover_cache,
                                album_id,
                                size,
                            )
                            .await
                        }
                        Err(_) => None,
                    }
                } else if let Some(id_str) = path.strip_prefix("/track/") {
                    let clean = id_str.trim_matches('/');
                    match uuid::Uuid::parse_str(clean) {
                        Ok(track_id) => {
                            covers::resolve_track_cover(
                                &state.db,
                                &state.cover_cache,
                                track_id,
                                size,
                            )
                            .await
                        }
                        Err(_) => None,
                    }
                } else if let Some(artist_raw) = path.strip_prefix("/artist/") {
                    let artist_name = covers::percent_decode(artist_raw.trim_matches('/'));
                    if artist_name.trim().is_empty() {
                        None
                    } else {
                        covers::resolve_artist_photo(&state.cover_cache, &artist_name, size).await
                    }
                } else {
                    None
                };

                let response = match image {
                    Some(img) => tauri::http::Response::builder()
                        .status(200)
                        .header("Content-Type", img.mime)
                        .header("Cache-Control", "public, max-age=3600")
                        .body(img.bytes)
                        .unwrap_or_else(|_| {
                            tauri::http::Response::builder()
                                .status(500)
                                .body(Vec::new())
                                .expect("static response")
                        }),
                    None => tauri::http::Response::builder()
                        .status(404)
                        .body(Vec::new())
                        .expect("static response"),
                };
                responder.respond(response);
            });
        })
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            let db_path = app_data_dir.join("soulcrate.db");
            let cover_cache = Arc::new(CoverCache::new(app_data_dir.join("cover_cache")));

            let db = tauri::async_runtime::block_on(SqliteDb::connect(&db_path))
                .map_err(|e| std::io::Error::other(e.to_string()))?;

            let bus = EventBus::new(256);
            let repo: Arc<dyn LibraryRepository> = Arc::new(db.clone());
            let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
            let scanner = Arc::new(LibraryScanner::new(
                repo.clone(),
                metadata.clone(),
                bus.clone(),
            ));
            let backup_root = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("library_backups");
            let mutations = Arc::new(MutationManager::new(
                metadata.clone(),
                repo.clone(),
                backup_root,
            ));
            let reorganizer = Arc::new(LibraryReorganizer::new(repo.clone(), mutations.clone()));
            let tag_editor = Arc::new(TagEditorService::new(metadata.clone(), mutations.clone()));
            let audit_repo: Arc<dyn soulcrate_core::AuditRepository> = Arc::new(db.clone());
            let audit = Arc::new(TagAudit::new(
                audit_repo,
                tag_editor.clone(),
                metadata.clone(),
                Arc::new(bus.clone()),
            ));
            let discogs_client = DiscogsHttpClient::new(
                DiscogsConfig {
                    token: std::env::var("DISCOGS_TOKEN").ok(),
                    ..Default::default()
                },
                db.clone(),
            )
            .map_err(|e| std::io::Error::other(e.to_string()))?;
            let discogs: Arc<dyn DiscogsClient> = Arc::new(discogs_client);
            let tagger = Arc::new(AutoTagger::new(
                discogs.clone(),
                Arc::new(DefaultReleaseMatcher),
                metadata,
                db.clone(),
                bus.clone(),
            ));
            let player: Arc<dyn AudioPlayer> = Arc::new(NativeAudioPlayer::new(bus.clone()));
            let soulseek = Arc::new(NativeSoulseekClient::new(db.clone(), bus.clone()));
            let pipeline = Arc::new(DownloadPipelineService::new(
                db.clone(),
                bus.clone(),
                tagger.clone(),
                soulseek.config().staging_root.clone(),
            ));
            tauri::async_runtime::spawn(pipeline.clone().run());

            let handle = app.handle().clone();
            let mut rx = bus.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(ev) = rx.recv().await {
                    let _ = handle.emit("soulcrate-event", &ev);
                }
            });

            let tracker_repo = repo;
            let tracker_player = player.clone();
            let tracker_bus = bus.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) =
                    restore_player_queue(tracker_repo.as_ref(), tracker_player.as_ref()).await
                {
                    tracing::warn!(error = %e, "failed to restore persisted player queue");
                }
                drop(spawn_play_tracker(
                    &tracker_bus,
                    tracker_repo,
                    tracker_player,
                ));
            });

            // La biblioteca sagrada amanece bloqueada (spec 2026-12-24 §2.4).
            // Fail-closed: si no se puede forzar solo lectura, no se abre la app.
            tauri::async_runtime::block_on(commands::library::lock_library_at_startup(&mutations))
                .map_err(|e| format!("bloqueo de arranque fallido: {e}"))?;

            app.manage(UiState {
                db,
                player,
                scanner,
                tag_editor,
                discogs,
                tagger,
                reorganizer,
                soulseek,
                pipeline,
                cover_cache,
                mutations,
                bus,
                audit,
                deep_cancel: Arc::new(Mutex::new(None)),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::library::search_library,
            commands::library::list_albums,
            commands::library::list_artists,
            commands::library::list_tracks,
            commands::library::fetch_album_cover,
            commands::library::fetch_artist_photo,
            commands::library::list_facets,
            commands::library::library_health,
            commands::library::library_dashboard,
            commands::library::library_safety,
            commands::library::set_library_write_mode,
            commands::library::set_backup_retention,
            commands::library::prune_backup_copies,
            commands::library::list_mutation_plans,
            commands::library::get_mutation_plan_detail,
            commands::library::undo_mutation_plan,
            commands::playlists::list_playlists,
            commands::playlists::create_playlist,
            commands::playlists::get_playlist,
            commands::playlists::delete_playlist,
            commands::playlists::add_playlist_tracks,
            commands::playlists::remove_playlist_track,
            commands::playlists::set_favorite,
            commands::playlists::set_rating,
            commands::settings::get_ui_settings,
            commands::settings::save_ui_settings,
            commands::library::reorganize_preview,
            commands::library::reorganize_apply,
            commands::library::reorganize_undo,
            commands::library::autotag_preview,
            commands::library::autotag_plan,
            commands::library::autotag_apply,
            commands::library::list_genres,
            commands::library::scan_library,
            commands::library::list_library_roots,
            commands::library::add_library_root,
            commands::library::set_library_root_write,
            commands::library::remove_library_root,
            commands::library::get_album,
            commands::tags::tags_open_dir,
            commands::tags::tags_inspect,
            commands::tags::tags_apply_preview,
            commands::tags::tags_apply,
            commands::tags::tags_convert_preview,
            commands::tags::tags_convert_apply,
            commands::tags::tags_actions_preview,
            commands::tags::tags_actions_apply,
            commands::tags::tags_undo,
            commands::tags::tags_cover_inspect,
            commands::tags::tags_cover_import_plan,
            commands::tags::tags_cover_import,
            commands::tags::tags_cover_export_plan,
            commands::tags::tags_cover_export,
            commands::tags::tags_cover_remove_plan,
            commands::tags::tags_cover_remove,
            commands::tags::tags_discogs_search,
            commands::tags::tags_discogs_release,
            commands::tags::tags_discogs_plan,
            commands::tags::tags_discogs_apply,
            commands::player::player_snapshot,
            commands::player::player_play,
            commands::player::player_pause,
            commands::player::player_stop,
            commands::player::player_next,
            commands::player::player_previous,
            commands::player::player_seek,
            commands::player::player_set_volume,
            commands::player::player_set_muted,
            commands::player::player_set_replay_gain,
            commands::player::player_play_album,
            commands::player::player_play_tracks,
            commands::player::player_enqueue,
            commands::library::list_pending_reviews,
            commands::library::resolve_review,
            commands::soulseek::list_downloads,
            commands::soulseek::soulseek_connect,
            commands::soulseek::soulseek_disconnect,
            commands::soulseek::soulseek_status,
            commands::soulseek::soulseek_update_shares,
            commands::soulseek::soulseek_search,
            commands::soulseek::soulseek_search_results,
            commands::soulseek::soulseek_enqueue_album,
            commands::soulseek::soulseek_cancel_download,
            commands::soulseek::soulseek_list_contacts,
            commands::soulseek::soulseek_add_contact,
            commands::soulseek::soulseek_remove_contact,
            commands::soulseek::soulseek_refresh_contact,
            commands::soulseek::soulseek_chat_history,
            commands::soulseek::soulseek_send_chat,
            commands::soulseek::soulseek_set_away,
            commands::soulseek::soulseek_list_uploads,
            commands::soulseek::soulseek_cancel_upload,
            commands::soulseek::soulseek_set_upload_limit,
            commands::soulseek::soulseek_list_rooms,
            commands::soulseek::soulseek_join_room,
            commands::soulseek::soulseek_leave_room,
            commands::soulseek::soulseek_room_history,
            commands::soulseek::soulseek_send_room_message,
            commands::soulseek::soulseek_room_directory,
            commands::soulseek::soulseek_refresh_room_directory,
            commands::soulseek::soulseek_room_search,
            commands::soulseek::soulseek_browse_user,
            commands::soulseek::soulseek_anti_leecher_status,
            commands::soulseek::soulseek_update_anti_leecher,
            commands::soulseek::soulseek_process_staged_downloads,
            commands::converter::run_conversion,
            commands::audit::audit_run_instant,
            commands::audit::audit_run_deep,
            commands::audit::audit_pause_deep,
            commands::audit::audit_list_issues,
            commands::audit::audit_set_issue_status,
            commands::audit::audit_propose_fix,
            commands::audit::audit_preview_fix,
            commands::audit::audit_apply_fix,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SoulCrate Tauri application");
}
