use soulcrate_core::{AudioPlayer, DiscogsClient, EventBus, LibraryRepository, MetadataStore};
use soulcrate_daemon::{
    DaemonState, DownloadPipelineService, build_router, default_cover_cache_dir,
    default_library_backup_dir,
};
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
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let bind_addr =
        std::env::var("SOULCRATE_BIND").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
    let db_path = PathBuf::from(
        std::env::var("SOULCRATE_DB_PATH").unwrap_or_else(|_| "./soulcrate.db".to_string()),
    );

    let db = SqliteDb::connect(&db_path).await?;
    let bus = EventBus::new(256);
    let repo: Arc<dyn LibraryRepository> = Arc::new(db.clone());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let scanner = Arc::new(LibraryScanner::new(
        repo.clone(),
        metadata.clone(),
        bus.clone(),
    ));
    let mutations = Arc::new(MutationManager::new(
        metadata.clone(),
        repo.clone(),
        default_library_backup_dir(),
    ));
    let reorganizer = Arc::new(LibraryReorganizer::new(repo, mutations.clone()));
    let tag_editor = Arc::new(TagEditorService::new(metadata.clone(), mutations.clone()));
    let audit_repo: Arc<dyn soulcrate_core::AuditRepository> = Arc::new(db.clone());
    let audit = Arc::new(TagAudit::new(
        audit_repo,
        tag_editor.clone(),
        metadata.clone(),
        Arc::new(bus.clone()),
    ));
    let discogs: Arc<dyn DiscogsClient> = Arc::new(DiscogsHttpClient::new(
        DiscogsConfig {
            token: std::env::var("DISCOGS_TOKEN").ok(),
            ..Default::default()
        },
        db.clone(),
    )?);
    let tagger = Arc::new(AutoTagger::new(
        discogs.clone(),
        Arc::new(DefaultReleaseMatcher),
        metadata,
        db.clone(),
        bus.clone(),
    ));
    let player: Arc<dyn AudioPlayer> = Arc::new(NativeAudioPlayer::new_headless(bus.clone()));
    let soulseek = Arc::new(NativeSoulseekClient::new(db.clone(), bus.clone()));
    let pipeline = Arc::new(DownloadPipelineService::new(
        db.clone(),
        bus.clone(),
        tagger.clone(),
        soulseek.config().staging_root.clone(),
    ));
    tokio::spawn(pipeline.clone().run());
    let cover_cache = Arc::new(CoverCache::new(default_cover_cache_dir()));

    let tracker_repo: Arc<dyn LibraryRepository> = Arc::new(db.clone());
    if let Err(e) = restore_player_queue(tracker_repo.as_ref(), player.as_ref()).await {
        tracing::warn!(error = %e, "failed to restore persisted player queue");
    }
    let _play_tracker = spawn_play_tracker(&bus, tracker_repo, player.clone());

    let state = DaemonState {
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
        audit,
        bus,
    };

    let listener = TcpListener::bind(&bind_addr).await?;
    tracing::info!(addr = %bind_addr, db = %db_path.display(), "soulcrate-daemon listening");

    axum::serve(listener, build_router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("shutting down soulcrate-daemon");
        })
        .await?;

    Ok(())
}
