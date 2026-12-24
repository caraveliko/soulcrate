use soulcrate_core::{AudioPlayer, DiscogsClient, EventBus, LibraryRepository, MetadataStore};
use soulcrate_daemon::{DaemonState, DownloadPipelineService};
use soulcrate_db::SqliteDb;
use soulcrate_library::{
    CoverCache, LibraryReorganizer, LibraryScanner, LoftyMetadataStore, MutationManager, TagAudit,
    TagEditorService,
};
use soulcrate_player::NativeAudioPlayer;
use soulcrate_soulseek::NativeSoulseekClient;
use soulcrate_tagger::{AutoTagger, DefaultReleaseMatcher, DiscogsConfig, DiscogsHttpClient};
use std::sync::Arc;
use uuid::Uuid;

pub(crate) fn make_test_state_with_discogs(
    db: SqliteDb,
    bus: EventBus,
    discogs_base_url: String,
) -> DaemonState {
    let repo: Arc<dyn LibraryRepository> = Arc::new(db.clone());
    let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
    let scanner = Arc::new(LibraryScanner::new(
        repo.clone(),
        metadata.clone(),
        bus.clone(),
    ));
    let backup_root =
        std::env::temp_dir().join(format!("soulcrate-test-backups-{}", Uuid::new_v4()));
    let mutations = Arc::new(MutationManager::new(
        metadata.clone(),
        repo.clone(),
        backup_root,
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
    let discogs: Arc<dyn DiscogsClient> = Arc::new(
        DiscogsHttpClient::new(
            DiscogsConfig {
                base_url: discogs_base_url,
                token: None,
                user_agent: "SoulCrateTest/0.1".to_string(),
                requests_per_minute: 60,
            },
            db.clone(),
        )
        .unwrap(),
    );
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
        std::env::temp_dir().join(format!("soulcrate-test-staging-{}", Uuid::new_v4())),
    ));
    let cover_cache = Arc::new(CoverCache::new(
        std::env::temp_dir().join(format!("soulcrate-test-covers-{}", Uuid::new_v4())),
    ));
    DaemonState {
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
    }
}

pub(crate) fn make_test_state(db: SqliteDb, bus: EventBus) -> DaemonState {
    make_test_state_with_discogs(db, bus, "https://api.discogs.com".to_string())
}

pub(crate) async fn unlock_writes(client: &reqwest::Client, base: &str) {
    let resp = client
        .put(format!("{base}/api/library/safety"))
        .json(&serde_json::json!({ "write_mode": "approval_required" }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
}

pub(crate) async fn enable_root_writes(
    client: &reqwest::Client,
    base: &str,
    root: &std::path::Path,
) {
    let root_path = soulcrate_core::normalize_library_root(root);
    let resp = client
        .put(format!("{base}/api/library/roots/write"))
        .json(&serde_json::json!({ "root_path": root_path, "write_enabled": true }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
}

pub(crate) async fn add_writable_root(
    client: &reqwest::Client,
    base: &str,
    root: &std::path::Path,
) {
    let root_path = soulcrate_core::normalize_library_root(root);
    let resp = client
        .post(format!("{base}/api/library/roots"))
        .json(&serde_json::json!({ "root_path": root_path, "label": null }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    enable_root_writes(client, base, root).await;
}
