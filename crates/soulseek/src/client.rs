use crate::antileech::{AntiLeecher, AntiLeecherSettings, AntiLeecherStatus};
use crate::config::SoulseekClientConfig;
use crate::peer_manager::PeerManager;
use crate::protocol::{PeerConnType, ServerMessage, USER_STATUS_AWAY, USER_STATUS_ONLINE};
use crate::scheduler::{
    FileStreamOpener, FileStreamRequest, OpenedFileStream, TransferScheduler,
    TransferSchedulerConfig,
};
use crate::search::{AlbumSearchGroup, SearchAggregator, to_soulseek_entry};
use crate::session::{self, PeerAddressWaiters, SessionContext};
use crate::uploads::UploadManager;
use async_trait::async_trait;
use chrono::Utc;
use soulcrate_core::{
    AppEvent, AudioFormat, CoreError, CoreResult, DownloadRecord, DownloadStatus, EventBus,
    LibraryRepository, SoulseekChatMessage, SoulseekClient, SoulseekContact, SoulseekCredentials,
    SoulseekRoom, SoulseekRoomMessage, SoulseekRoomSummary, SoulseekUpload, UserDirectoryTree,
};
use soulcrate_db::SqliteDb;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use walkdir::WalkDir;

/// Scans shared directories and returns `(unique_dir_count, audio_file_count)`.
#[must_use]
pub fn scan_shared_directories(shared_dirs: &[PathBuf]) -> (usize, usize) {
    let mut dirs = HashSet::new();
    let mut files = 0usize;
    for root in shared_dirs {
        for entry in WalkDir::new(root).follow_links(false).into_iter().flatten() {
            let path = entry.path();
            if path.is_file()
                && let Some(ext) = path.extension().and_then(|e| e.to_str())
                && AudioFormat::from_extension(ext).is_some()
            {
                files += 1;
                if let Some(parent) = path.parent() {
                    dirs.insert(parent.to_path_buf());
                }
            }
        }
    }
    (dirs.len(), files)
}

/// Native asynchronous Soulseek P2P client over `tokio::net` and `bytes`.
pub struct NativeSoulseekClient {
    db: SqliteDb,
    bus: EventBus,
    config: Arc<SoulseekClientConfig>,
    outbound_tx: Arc<Mutex<Option<mpsc::Sender<ServerMessage>>>>,
    connection_cancel: Arc<Mutex<Option<CancellationToken>>>,
    download_tokens: Arc<Mutex<HashMap<Uuid, CancellationToken>>>,
    search_aggregator: Arc<Mutex<SearchAggregator>>,
    peer_manager: Arc<PeerManager>,
    peer_address_waiters: PeerAddressWaiters,
    scheduler: Arc<TransferScheduler>,
    uploads: UploadManager,
    username: Arc<Mutex<Option<String>>>,
    next_token: AtomicU32,
}

impl NativeSoulseekClient {
    /// Creates a client with the default [`SoulseekClientConfig`].
    #[must_use]
    pub fn new(db: SqliteDb, bus: EventBus) -> Self {
        Self::with_config(db, bus, SoulseekClientConfig::default())
    }

    /// Creates a client with an explicit configuration (staging dir, limits, timeouts).
    #[must_use]
    pub fn with_config(db: SqliteDb, bus: EventBus, config: SoulseekClientConfig) -> Self {
        let config = Arc::new(config);
        let search_aggregator = Arc::new(Mutex::new(SearchAggregator::new()));
        let anti_leecher = Arc::new(AntiLeecher::new(config.anti_leecher.clone()));
        let outbound_tx: Arc<Mutex<Option<mpsc::Sender<ServerMessage>>>> =
            Arc::new(Mutex::new(None));
        let username = Arc::new(Mutex::new(None));
        let peer_address_waiters: PeerAddressWaiters = Arc::new(Mutex::new(HashMap::new()));
        let peer_manager = Arc::new(PeerManager::with_session(
            bus.clone(),
            Arc::clone(&search_aggregator),
            anti_leecher,
            Arc::clone(&outbound_tx),
            Arc::clone(&peer_address_waiters),
            Arc::clone(&username),
        ));
        let scheduler = Arc::new(TransferScheduler::new(
            TransferSchedulerConfig {
                max_concurrent_downloads: config.max_concurrent_downloads,
                max_per_peer: config.max_per_peer,
                max_download_bps: config.max_download_bps,
                max_retries: config.max_retries,
                staging_root: config.staging_root.clone(),
            },
            db.clone(),
            bus.clone(),
        ));
        let uploads = UploadManager::new(
            Arc::clone(&peer_manager),
            Arc::clone(&outbound_tx),
            Arc::clone(&peer_address_waiters),
            peer_manager.shared_index(),
            peer_manager.upload_queue(),
            Arc::clone(&username),
            db.clone(),
            bus.clone(),
            Arc::clone(&config),
        );
        uploads.spawn();

        Self {
            db,
            bus,
            config,
            outbound_tx,
            connection_cancel: Arc::new(Mutex::new(None)),
            download_tokens: Arc::new(Mutex::new(HashMap::new())),
            search_aggregator,
            peer_manager,
            peer_address_waiters,
            scheduler,
            uploads,
            username,
            next_token: AtomicU32::new(1),
        }
    }

    #[must_use]
    pub fn peer_manager(&self) -> Arc<PeerManager> {
        Arc::clone(&self.peer_manager)
    }

    #[must_use]
    pub fn config(&self) -> &SoulseekClientConfig {
        &self.config
    }

    /// Returns the anti-leecher filter (verdict cache, allowlist and blocklist).
    #[must_use]
    pub fn anti_leecher(&self) -> Arc<AntiLeecher> {
        self.peer_manager.anti_leecher()
    }

    /// Current anti-leecher settings and cached verdict count.
    #[must_use]
    pub fn anti_leecher_status(&self) -> AntiLeecherStatus {
        self.peer_manager.anti_leecher().status()
    }

    /// Applies new anti-leecher settings at runtime and persists them so they are
    /// restored automatically on the next connection/restart.
    pub async fn update_anti_leecher(
        &self,
        settings: AntiLeecherSettings,
    ) -> CoreResult<AntiLeecherStatus> {
        let config = settings.to_config();
        self.peer_manager.anti_leecher().replace_config(config);
        let status = self.anti_leecher_status();
        let encoded = serde_json::to_string(&status.settings)
            .map_err(|error| CoreError::Internal(format!("serialize anti-leecher: {error}")))?;
        self.db
            .set_app_setting("soulseek_antileecher", &encoded)
            .await?;
        Ok(status)
    }

    /// Shared directories persisted from the last `update_shared_index` call.
    pub async fn persisted_shared_dirs(&self) -> CoreResult<Vec<PathBuf>> {
        let raw = self
            .db
            .get_app_setting("soulseek_shared_dirs")
            .await?
            .unwrap_or_default();
        Ok(raw
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect())
    }

    /// Whether our persisted presence is `away`.
    pub async fn is_away(&self) -> CoreResult<bool> {
        Ok(self
            .db
            .get_app_setting("soulseek_away")
            .await?
            .is_some_and(|value| value.trim() == "1"))
    }

    async fn rebuild_shared_index(&self, shared_dirs: Vec<PathBuf>) -> CoreResult<usize> {
        let attrs = self
            .db
            .list_shared_audio_attributes()
            .await
            .unwrap_or_default();
        // Directory walking, metadata reads and zlib pre-compression are blocking CPU/IO
        // work: run them off the async runtime and only take the write lock to swap.
        let built = tokio::task::spawn_blocking(move || {
            let mut index = crate::shares::SharedIndex::new();
            let (dirs, files) = index.rebuild_with_attrs(&shared_dirs, &attrs)?;
            Ok::<_, CoreError>((index, dirs, files))
        })
        .await
        .map_err(|error| CoreError::Internal(format!("share index task failed: {error}")))?;
        let (index, dirs, files) = built?;
        *self.peer_manager.shared_index().write().await = index;
        let dirs_u32 = u32::try_from(dirs).unwrap_or(u32::MAX);
        let files_u32 = u32::try_from(files).unwrap_or(u32::MAX);
        self.peer_manager
            .set_shared_counts(dirs_u32, files_u32)
            .await;
        Ok(files)
    }

    /// Current global upload bandwidth cap in bytes/sec (`None` = unlimited).
    #[must_use]
    pub fn upload_limit_bps(&self) -> Option<u64> {
        self.uploads.limit_bps()
    }

    pub async fn bound_listen_port(&self) -> Option<u16> {
        self.peer_manager.listen_port().await
    }

    pub async fn is_connected(&self) -> bool {
        self.outbound_tx.lock().await.is_some()
    }

    /// Returns the currently logged-in Soulseek username, if any.
    pub async fn current_username(&self) -> Option<String> {
        self.username.lock().await.clone()
    }

    pub async fn get_search_results(&self, search_id: Uuid) -> Vec<AlbumSearchGroup> {
        self.search_aggregator.lock().await.get_results(search_id)
    }

    pub async fn request_peer_address(
        &self,
        username: &str,
        timeout: Duration,
    ) -> CoreResult<SocketAddr> {
        let sender = self.outbound_sender().await?;
        session::request_peer_address_via(&self.peer_address_waiters, &sender, username, timeout)
            .await
    }

    async fn outbound_sender(&self) -> CoreResult<mpsc::Sender<ServerMessage>> {
        self.outbound_tx
            .lock()
            .await
            .clone()
            .ok_or_else(|| CoreError::Network("not connected to Soulseek server".to_string()))
    }

    async fn local_username(&self) -> CoreResult<String> {
        self.username
            .lock()
            .await
            .clone()
            .ok_or_else(|| CoreError::Network("not logged in to Soulseek".to_string()))
    }

    fn next_token(&self) -> u32 {
        let token = self.next_token.fetch_add(1, Ordering::SeqCst);
        if token == 0 {
            self.next_token.fetch_add(1, Ordering::SeqCst)
        } else {
            token
        }
    }

    fn make_download_opener(&self) -> FileStreamOpener {
        let peer_manager = Arc::clone(&self.peer_manager);
        let config = Arc::clone(&self.config);
        let outbound_tx = Arc::clone(&self.outbound_tx);
        let waiters = Arc::clone(&self.peer_address_waiters);
        let username = Arc::clone(&self.username);

        Arc::new(move |request: FileStreamRequest| {
            let peer_manager = Arc::clone(&peer_manager);
            let config = Arc::clone(&config);
            let outbound_tx = Arc::clone(&outbound_tx);
            let waiters = Arc::clone(&waiters);
            let username = Arc::clone(&username);
            Box::pin(async move {
                let sender = outbound_tx.lock().await.clone().ok_or_else(|| {
                    CoreError::Network("not connected to Soulseek server".to_string())
                })?;
                let local_username =
                    username.lock().await.clone().ok_or_else(|| {
                        CoreError::Network("not logged in to Soulseek".to_string())
                    })?;

                let peer_addr = session::request_peer_address_via(
                    &waiters,
                    &sender,
                    &request.peer_username,
                    config.peer_address_timeout,
                )
                .await?;

                let connect_fut = peer_manager.connect_peer_dual(
                    &local_username,
                    &request.peer_username,
                    Some(peer_addr),
                    PeerConnType::Peer,
                    &sender,
                    config.direct_peer_timeout,
                    config.pierce_timeout,
                );
                let peer_stream = tokio::select! {
                    () = request.cancel.cancelled() => {
                        return Err(CoreError::Network("download cancelled".to_string()));
                    }
                    result = connect_fut => result?,
                };

                let negotiated = peer_manager
                    .request_download_over_peer_stream(
                        peer_stream,
                        &request.remote_path,
                        config.download_queue_timeout,
                        config.file_connect_timeout,
                        &request.cancel,
                    )
                    .await?;

                Ok(OpenedFileStream {
                    stream: negotiated.stream,
                    file_size: negotiated.file_size,
                })
            })
        })
    }

    fn spawn_download_task(
        &self,
        download_id: Uuid,
        batch_id: Option<String>,
        peer_username: String,
        remote_path: String,
        cancel: CancellationToken,
    ) {
        let scheduler = Arc::clone(&self.scheduler);
        let opener = self.make_download_opener();
        let tokens = Arc::clone(&self.download_tokens);
        tokio::spawn(async move {
            if let Err(error) = scheduler
                .schedule_download_with_opener(
                    opener,
                    download_id,
                    batch_id,
                    &peer_username,
                    &remote_path,
                    0,
                    cancel,
                )
                .await
            {
                tracing::warn!(%download_id, error = %error, "Soulseek download failed");
            }
            tokens.lock().await.remove(&download_id);
        });
    }
}
#[async_trait]
impl SoulseekClient for NativeSoulseekClient {
    #[allow(clippy::too_many_lines)]
    async fn connect(
        &self,
        creds: SoulseekCredentials,
        cancel: CancellationToken,
    ) -> CoreResult<()> {
        if self.is_connected().await {
            return Err(CoreError::Network(
                "already connected to Soulseek".to_string(),
            ));
        }
        if let Some(previous) = self.connection_cancel.lock().await.take() {
            previous.cancel();
        }

        let creds = SoulseekCredentials {
            server_addr: creds.server_addr.trim().to_string(),
            username: creds.username.trim().to_string(),
            password: creds.password,
            listen_port: creds.listen_port,
        };

        let (stream, info) = session::open_server_session(&creds, &self.config).await?;
        tracing::info!(
            user = %creds.username,
            motd = %info.motd,
            ip = ?info.ip,
            supporter = info.is_supporter,
            "Soulseek login accepted"
        );

        let requested_addr = SocketAddr::from(([0, 0, 0, 0], creds.listen_port));
        let bound_port = match self
            .peer_manager
            .start_listener(requested_addr, cancel.child_token())
            .await
        {
            Ok(port) => port,
            Err(error) => {
                tracing::warn!(
                    error = %error,
                    requested_port = creds.listen_port,
                    "requested Soulseek listen port unavailable; using an ephemeral port"
                );
                self.peer_manager
                    .start_listener(SocketAddr::from(([0, 0, 0, 0], 0)), cancel.child_token())
                    .await?
            }
        };

        *self.connection_cancel.lock().await = Some(cancel.clone());
        *self.username.lock().await = Some(creds.username.clone());
        // Ensure the upload server task is running (deferred spawns happen here, inside
        // the async runtime).
        self.uploads.spawn();
        // Restore the persisted upload bandwidth cap (applies across restarts).
        if let Ok(Some(value)) = self.db.get_app_setting("soulseek_upload_limit_bps").await
            && let Ok(parsed) = value.trim().parse::<u64>()
        {
            self.uploads.set_limit_bps((parsed > 0).then_some(parsed));
        }
        // Restore persisted anti-leecher settings and profile description.
        if let Ok(Some(raw)) = self.db.get_app_setting("soulseek_antileecher").await
            && let Ok(settings) = serde_json::from_str::<AntiLeecherSettings>(&raw)
        {
            self.peer_manager
                .anti_leecher()
                .replace_config(settings.to_config());
        }
        if let Ok(Some(description)) = self
            .db
            .get_app_setting("soulseek_profile_description")
            .await
            && !description.trim().is_empty()
        {
            self.peer_manager
                .set_profile_description(description.trim().to_string())
                .await;
        }
        // Auto-index persisted shared folders so sharing is active right after login.
        if let Ok(dirs) = self.persisted_shared_dirs().await
            && !dirs.is_empty()
            && let Err(error) = self.rebuild_shared_index(dirs).await
        {
            tracing::warn!(error = %error, "failed to rebuild shared index on connect");
        }

        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let ctx = SessionContext {
            bus: self.bus.clone(),
            db: self.db.clone(),
            config: Arc::clone(&self.config),
            peer_manager: Arc::clone(&self.peer_manager),
            outbound: Arc::clone(&self.outbound_tx),
            peer_address_waiters: Arc::clone(&self.peer_address_waiters),
            creds,
            listener_port: bound_port,
            cancel,
            ready: Mutex::new(Some(ready_tx)),
        };
        session::spawn_supervisor(ctx, stream);

        tokio::time::timeout(self.config.login_timeout, ready_rx)
            .await
            .map_err(|_| CoreError::Network("timeout starting the Soulseek session".to_string()))?
            .map_err(|_| {
                CoreError::Network("Soulseek session ended before it became ready".to_string())
            })?;
        // Automatic social-history retention (default 90 days, 0 disables pruning).
        let retention_days = self
            .db
            .get_app_setting("soulseek_history_retention_days")
            .await
            .ok()
            .flatten()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .unwrap_or(90);
        if retention_days > 0
            && let Err(error) = self.db.prune_soulseek_history(retention_days).await
        {
            tracing::warn!(error = %error, "failed to prune Soulseek social history");
        }
        Ok(())
    }

    async fn disconnect(&self) -> CoreResult<()> {
        if let Some(cancel) = self.connection_cancel.lock().await.take() {
            cancel.cancel();
        }
        session::clear_outbound(&self.outbound_tx, &self.bus).await;
        // Cancel in-flight uploads and drop queued requests so they do not leak across
        // sessions or remain stuck in `uploading`.
        self.uploads.shutdown().await;
        self.peer_manager.reset_distributed_state().await;
        *self.username.lock().await = None;
        Ok(())
    }

    async fn search(&self, query: &str) -> CoreResult<Uuid> {
        let query = query.trim();
        if query.is_empty() {
            return Err(CoreError::InvalidInput(
                "search query cannot be empty".to_string(),
            ));
        }
        let sender = self.outbound_sender().await?;

        let token = self.next_token();
        let search_id = Uuid::new_v4();
        self.search_aggregator
            .lock()
            .await
            .register_search(token, search_id);

        sender
            .send(ServerMessage::FileSearch {
                token,
                query: query.to_string(),
            })
            .await
            .map_err(|_| CoreError::Network("soulseek outbound channel closed".to_string()))?;

        Ok(search_id)
    }

    async fn room_search(&self, room: &str, query: &str) -> CoreResult<Uuid> {
        let room = validate_room_name(room)?;
        let query = query.trim();
        if query.is_empty() {
            return Err(CoreError::InvalidInput(
                "search query cannot be empty".to_string(),
            ));
        }
        let sender = self.outbound_sender().await?;
        let token = self.next_token();
        let search_id = Uuid::new_v4();
        self.search_aggregator
            .lock()
            .await
            .register_search(token, search_id);
        sender
            .send(ServerMessage::RoomSearch {
                room: room.to_string(),
                token,
                query: query.to_string(),
            })
            .await
            .map_err(|_| CoreError::Network("soulseek outbound channel closed".to_string()))?;
        Ok(search_id)
    }

    async fn browse_user(&self, username: &str) -> CoreResult<UserDirectoryTree> {
        let username = username.trim();
        if username.is_empty() {
            return Err(CoreError::InvalidInput(
                "Soulseek username cannot be empty".to_string(),
            ));
        }
        let sender = self.outbound_sender().await?;
        let local_username = self.local_username().await?;
        let peer_addr = session::request_peer_address_via(
            &self.peer_address_waiters,
            &sender,
            username,
            self.config.peer_address_timeout,
        )
        .await?;

        let stream = self
            .peer_manager
            .connect_peer_dual(
                &local_username,
                username,
                Some(peer_addr),
                PeerConnType::Peer,
                &sender,
                self.config.direct_peer_timeout,
                self.config.pierce_timeout,
            )
            .await?;

        let dirs = self
            .peer_manager
            .request_shares(stream, self.config.peer_request_timeout)
            .await?;

        let files: Vec<_> = dirs
            .into_iter()
            .flat_map(|dir| dir.files)
            .map(|entry| to_soulseek_entry(&entry))
            .collect();

        Ok(UserDirectoryTree {
            username: username.to_string(),
            files,
        })
    }

    async fn enqueue_download(
        &self,
        username: &str,
        remote_path: &str,
        batch_id: Option<String>,
    ) -> CoreResult<Uuid> {
        let username = username.trim();
        if username.is_empty() {
            return Err(CoreError::InvalidInput(
                "Soulseek username cannot be empty".to_string(),
            ));
        }
        let id = Uuid::new_v4();
        let now = Utc::now();
        let record = DownloadRecord {
            id,
            batch_id,
            soulseek_username: username.to_string(),
            remote_path: remote_path.to_string(),
            staging_path: None,
            total_bytes: 0,
            downloaded_bytes: 0,
            resume_offset_bytes: 0,
            status: DownloadStatus::Queued,
            priority: 0,
            retry_count: 0,
            max_retries: i32::try_from(self.config.max_retries).unwrap_or(i32::MAX),
            next_retry_at: None,
            error_message: None,
            conversion_profile: None,
            album_id: None,
            created_at: now,
            updated_at: now,
        };
        self.db.upsert_download(&record).await?;

        let cancel = CancellationToken::new();
        self.download_tokens.lock().await.insert(id, cancel.clone());
        self.bus.publish(AppEvent::DownloadStateChanged {
            download_id: id,
            status: DownloadStatus::Queued,
            error: None,
        });

        self.spawn_download_task(
            id,
            record.batch_id,
            username.to_string(),
            remote_path.to_string(),
            cancel,
        );
        Ok(id)
    }

    async fn cancel_download(&self, download_id: Uuid) -> CoreResult<()> {
        if let Some(token) = self.download_tokens.lock().await.remove(&download_id) {
            token.cancel();
        }
        let (downloaded, resume) = match self.db.get_download(download_id).await {
            Ok(Some(record)) => (record.downloaded_bytes, record.resume_offset_bytes),
            _ => (0, 0),
        };
        self.db
            .update_download_progress(download_id, downloaded, resume, DownloadStatus::Cancelled)
            .await?;
        self.bus.publish(AppEvent::DownloadStateChanged {
            download_id,
            status: DownloadStatus::Cancelled,
            error: None,
        });
        Ok(())
    }

    async fn update_shared_index(&self, shared_dirs: &[PathBuf]) -> CoreResult<usize> {
        let files = self.rebuild_shared_index(shared_dirs.to_vec()).await?;
        let persisted = shared_dirs
            .iter()
            .map(|dir| dir.to_string_lossy().trim().to_string())
            .filter(|dir| !dir.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        self.db
            .set_app_setting("soulseek_shared_dirs", &persisted)
            .await?;
        let (dirs_count, files_count) = self.peer_manager.shared_counts().await;
        if let Some(sender) = self.outbound_tx.lock().await.clone() {
            let _ = sender
                .send(ServerMessage::SharedFoldersFiles {
                    dirs: dirs_count,
                    files: files_count,
                })
                .await;
        }
        Ok(files)
    }

    async fn add_contact(&self, username: &str) -> CoreResult<SoulseekContact> {
        let display = username.trim();
        if display.is_empty() {
            return Err(CoreError::InvalidInput(
                "Soulseek username cannot be empty".to_string(),
            ));
        }
        let contact = self.db.add_soulseek_contact(display).await?;
        if let Some(sender) = self.outbound_tx.lock().await.clone() {
            let _ = sender
                .send(ServerMessage::WatchUser {
                    username: contact.username.clone(),
                })
                .await;
        }
        Ok(contact)
    }

    async fn remove_contact(&self, username: &str) -> CoreResult<()> {
        let display = username.trim();
        if display.is_empty() {
            return Err(CoreError::InvalidInput(
                "Soulseek username cannot be empty".to_string(),
            ));
        }
        self.db.remove_soulseek_contact(display).await?;
        if let Some(sender) = self.outbound_tx.lock().await.clone() {
            let _ = sender
                .send(ServerMessage::UnwatchUser {
                    username: display.to_string(),
                })
                .await;
        }
        Ok(())
    }

    async fn list_contacts(&self) -> CoreResult<Vec<SoulseekContact>> {
        self.db.list_soulseek_contacts().await
    }

    async fn refresh_contact(&self, username: &str) -> CoreResult<()> {
        let display = username.trim();
        if display.is_empty() {
            return Err(CoreError::InvalidInput(
                "Soulseek username cannot be empty".to_string(),
            ));
        }
        let sender = self.outbound_sender().await?;
        sender
            .send(ServerMessage::WatchUser {
                username: display.to_string(),
            })
            .await
            .map_err(|_| CoreError::Network("soulseek outbound channel closed".to_string()))?;
        Ok(())
    }

    async fn send_private_message(
        &self,
        username: &str,
        message: &str,
    ) -> CoreResult<SoulseekChatMessage> {
        let display = username.trim();
        let text = message.trim();
        if display.is_empty() {
            return Err(CoreError::InvalidInput(
                "Soulseek username cannot be empty".to_string(),
            ));
        }
        if text.is_empty() {
            return Err(CoreError::InvalidInput(
                "chat message cannot be empty".to_string(),
            ));
        }
        let sender = self.outbound_sender().await?;
        sender
            .send(ServerMessage::MessageUser {
                username: display.to_string(),
                message: text.to_string(),
            })
            .await
            .map_err(|_| CoreError::Network("soulseek outbound channel closed".to_string()))?;
        let stored = self
            .db
            .insert_soulseek_chat_message(display, "out", text, None)
            .await?
            .ok_or_else(|| CoreError::Database("failed to store chat message".to_string()))?;
        self.bus.publish(AppEvent::SoulseekPrivateMessage {
            username: stored.username.clone(),
            message: stored.message.clone(),
            timestamp: stored.timestamp.timestamp(),
            from_self: true,
        });
        Ok(stored)
    }

    async fn chat_history(
        &self,
        username: &str,
        limit: u32,
    ) -> CoreResult<Vec<SoulseekChatMessage>> {
        let limit = if limit == 0 { 200 } else { limit };
        self.db.list_soulseek_chat_messages(username, limit).await
    }

    async fn set_away(&self, away: bool) -> CoreResult<()> {
        let sender = self.outbound_sender().await?;
        let status = if away {
            USER_STATUS_AWAY
        } else {
            USER_STATUS_ONLINE
        };
        sender
            .send(ServerMessage::SetStatus { status })
            .await
            .map_err(|_| CoreError::Network("soulseek outbound channel closed".to_string()))?;
        self.db
            .set_app_setting("soulseek_away", if away { "1" } else { "0" })
            .await?;
        Ok(())
    }

    async fn cancel_upload(&self, username: &str, remote_path: &str) -> CoreResult<bool> {
        Ok(self.uploads.cancel_upload(username, remote_path).await)
    }

    async fn list_uploads(&self, limit: u32) -> CoreResult<Vec<SoulseekUpload>> {
        let limit = if limit == 0 { 100 } else { limit };
        self.db.list_soulseek_uploads(limit).await
    }

    async fn set_upload_limit_bps(&self, limit_bps: Option<u64>) -> CoreResult<()> {
        self.uploads.set_limit_bps(limit_bps);
        let stored = limit_bps.unwrap_or(0).to_string();
        self.db
            .set_app_setting("soulseek_upload_limit_bps", &stored)
            .await?;
        Ok(())
    }

    async fn join_room(&self, room: &str) -> CoreResult<()> {
        let room = validate_room_name(room)?;
        let sender = self.outbound_sender().await?;
        self.db.add_soulseek_room(room).await?;
        sender
            .send(ServerMessage::JoinRoom {
                room: room.to_string(),
                room_type: 0,
            })
            .await
            .map_err(|_| CoreError::Network("soulseek outbound channel closed".to_string()))?;
        Ok(())
    }

    async fn leave_room(&self, room: &str) -> CoreResult<()> {
        let room = validate_room_name(room)?;
        if let Some(sender) = self.outbound_tx.lock().await.clone() {
            let _ = sender
                .send(ServerMessage::LeaveRoom {
                    room: room.to_string(),
                })
                .await;
        }
        self.db.remove_soulseek_room(room).await?;
        Ok(())
    }

    async fn send_room_message(
        &self,
        room: &str,
        message: &str,
    ) -> CoreResult<SoulseekRoomMessage> {
        let room = validate_room_name(room)?;
        let text = message.trim();
        if text.is_empty() {
            return Err(CoreError::InvalidInput(
                "room message cannot be empty".to_string(),
            ));
        }
        let sender = self.outbound_sender().await?;
        sender
            .send(ServerMessage::SayChatroom {
                room: room.to_string(),
                message: text.to_string(),
            })
            .await
            .map_err(|_| CoreError::Network("soulseek outbound channel closed".to_string()))?;
        let own_username = self.username.lock().await.clone().unwrap_or_default();
        // The message gets persisted when the server echoes it back as ChatroomMessage.
        Ok(SoulseekRoomMessage {
            id: 0,
            room: room.to_string(),
            username: own_username,
            message: text.to_string(),
            from_self: true,
            timestamp: Utc::now(),
        })
    }

    async fn room_history(&self, room: &str, limit: u32) -> CoreResult<Vec<SoulseekRoomMessage>> {
        let limit = if limit == 0 { 200 } else { limit };
        self.db.list_soulseek_room_messages(room, limit).await
    }

    async fn list_rooms(&self) -> CoreResult<Vec<SoulseekRoom>> {
        self.db.list_soulseek_rooms().await
    }

    async fn list_room_directory(&self) -> CoreResult<Vec<SoulseekRoomSummary>> {
        self.db.list_soulseek_room_directory().await
    }

    async fn refresh_room_directory(&self) -> CoreResult<()> {
        let sender = self.outbound_sender().await?;
        sender
            .send(ServerMessage::RoomListRequest)
            .await
            .map_err(|_| CoreError::Network("soulseek outbound channel closed".to_string()))?;
        Ok(())
    }
}

fn validate_room_name(room: &str) -> CoreResult<&str> {
    let trimmed = room.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(
            "room name cannot be empty".to_string(),
        ));
    }
    if trimmed.len() > 24 || !trimmed.is_ascii() {
        return Err(CoreError::InvalidInput(
            "room names must be ASCII and at most 24 characters".to_string(),
        ));
    }
    if trimmed.contains("  ") {
        return Err(CoreError::InvalidInput(
            "room names cannot contain consecutive spaces".to_string(),
        ));
    }
    Ok(trimmed)
}
