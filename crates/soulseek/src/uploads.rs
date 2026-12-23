//! Upload server: serves locally shared files to peers that request them.
//!
//! Flow (uploader role):
//! 1. A peer sends `QueueUpload`; the peer manager enqueues it in [`UploadQueue`] and
//!    wakes this manager.
//! 2. When a slot is free, the manager resolves the local file, records the attempt in the
//!    database and sends `TransferRequest` (direction = upload) over the peer's `P`
//!    connection.
//! 3. After an allowed `TransferResponse`, it opens the `F` connection (direct or via
//!    `ConnectToPeer` + `PierceFirewall`) and streams the file with resume support.
//!
//! The manager supports cancelling queued or in-flight uploads and changing the global
//! upload bandwidth cap at runtime.

use crate::config::SoulseekClientConfig;
use crate::peer_manager::PeerManager;
use crate::protocol::{PeerMessage, ServerMessage, TRANSFER_DIRECTION_UPLOAD};
use crate::session::{PeerAddressWaiters, normalize_username, request_peer_address_via};
use crate::shares::{SharedIndex, UploadQueue};
use crate::transfer::{BandwidthLimiter, upload_file_over_stream};
use soulcrate_core::{AppEvent, CoreError, EventBus, UploadStatus};
use soulcrate_db::SqliteDb;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use tokio::sync::{Mutex, Notify, RwLock, Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

enum UploadError {
    /// The downloader declined the upload offer (`TransferResponse` allowed = false).
    Denied(String),
    /// The upload was cancelled locally (queued entry removed or token cancelled).
    Cancelled,
    Other(CoreError),
}

impl From<CoreError> for UploadError {
    fn from(error: CoreError) -> Self {
        Self::Other(error)
    }
}

impl From<std::io::Error> for UploadError {
    fn from(error: std::io::Error) -> Self {
        Self::Other(CoreError::Io(error))
    }
}

struct ActiveUpload {
    cancel: CancellationToken,
}

struct UploadInner {
    peer_manager: Arc<PeerManager>,
    outbound_tx: Arc<Mutex<Option<mpsc::Sender<ServerMessage>>>>,
    peer_address_waiters: PeerAddressWaiters,
    upload_queue: Arc<Mutex<UploadQueue>>,
    shared_index: Arc<RwLock<SharedIndex>>,
    username: Arc<Mutex<Option<String>>>,
    db: SqliteDb,
    bus: EventBus,
    config: Arc<SoulseekClientConfig>,
    limiter: Arc<BandwidthLimiter>,
    semaphore: Arc<Semaphore>,
    notify: Arc<Notify>,
    active: StdMutex<HashMap<(String, String), ActiveUpload>>,
    next_token: AtomicU32,
    spawned: AtomicBool,
}

/// Background upload manager: drains the peer upload queue with bounded concurrency.
#[derive(Clone)]
pub struct UploadManager {
    inner: Arc<UploadInner>,
}

impl UploadManager {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        peer_manager: Arc<PeerManager>,
        outbound_tx: Arc<Mutex<Option<mpsc::Sender<ServerMessage>>>>,
        peer_address_waiters: PeerAddressWaiters,
        shared_index: Arc<RwLock<SharedIndex>>,
        upload_queue: Arc<Mutex<UploadQueue>>,
        username: Arc<Mutex<Option<String>>>,
        db: SqliteDb,
        bus: EventBus,
        config: Arc<SoulseekClientConfig>,
    ) -> Self {
        let notify = peer_manager.upload_notify();
        let limiter = Arc::new(BandwidthLimiter::new(config.max_upload_bps.unwrap_or(0)));
        Self {
            inner: Arc::new(UploadInner {
                peer_manager,
                outbound_tx,
                peer_address_waiters,
                upload_queue,
                shared_index,
                username,
                db,
                bus,
                limiter,
                semaphore: Arc::new(Semaphore::new(config.max_upload_slots.max(1))),
                notify,
                active: StdMutex::new(HashMap::new()),
                next_token: AtomicU32::new(50_000),
                spawned: AtomicBool::new(false),
                config,
            }),
        }
    }

    /// Spawns the upload scheduler loop on the current Tokio runtime (idempotent).
    ///
    /// If called outside a Tokio runtime context (e.g. during a synchronous GUI setup),
    /// the spawn is deferred and retried on the next call (typically from `connect`).
    pub fn spawn(&self) {
        if self.inner.spawned.swap(true, Ordering::SeqCst) {
            return;
        }
        if tokio::runtime::Handle::try_current().is_err() {
            self.inner.spawned.store(false, Ordering::SeqCst);
            tracing::debug!("upload manager spawn deferred: no Tokio runtime context");
            return;
        }
        let manager = self.clone();
        tokio::spawn(async move {
            manager.run().await;
        });
    }
    /// Sets the global upload bandwidth cap in bytes per second (`None` = unlimited).
    pub fn set_limit_bps(&self, limit_bps: Option<u64>) {
        self.inner.limiter.set_rate(limit_bps.unwrap_or(0));
    }

    /// Returns the current upload bandwidth cap (`None` = unlimited).
    #[must_use]
    pub fn limit_bps(&self) -> Option<u64> {
        match self.inner.limiter.rate() {
            0 => None,
            rate => Some(rate),
        }
    }

    /// Cancels all active uploads and clears queued requests (called on disconnect).
    pub async fn shutdown(&self) {
        let cancels: Vec<CancellationToken> = self
            .inner
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|active| active.cancel.clone())
            .collect();
        for cancel in cancels {
            cancel.cancel();
        }
        let mut queue = self.inner.upload_queue.lock().await;
        queue.clear();
    }

    /// Cancels a queued or in-progress upload. Returns `true` if something was cancelled.
    pub async fn cancel_upload(&self, peer_username: &str, virtual_path: &str) -> bool {
        let key = (normalize_username(peer_username), virtual_path.to_string());
        let active_cancel = self
            .inner
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .map(|active| active.cancel.clone());
        if let Some(cancel) = active_cancel {
            cancel.cancel();
            return true;
        }
        let removed = self
            .inner
            .upload_queue
            .lock()
            .await
            .remove(peer_username, virtual_path);
        if removed {
            self.inner
                .emit_state(peer_username, virtual_path, UploadStatus::Cancelled, None);
        }
        removed
    }

    async fn run(self) {
        loop {
            if self.inner.upload_queue.lock().await.is_empty() {
                self.inner.notify.notified().await;
                continue;
            }
            let Ok(permit) = Arc::clone(&self.inner.semaphore).acquire_owned().await else {
                break;
            };
            let next = self.inner.upload_queue.lock().await.pop_next();
            let Some((peer_username, virtual_path)) = next else {
                drop(permit);
                continue;
            };
            let manager = self.clone();
            tokio::spawn(async move {
                manager.run_upload(peer_username, virtual_path).await;
                drop(permit);
                manager.inner.notify.notify_one();
            });
        }
    }
    async fn run_upload(&self, peer_username: String, virtual_path: String) {
        let inner = &self.inner;
        let key = (normalize_username(&peer_username), virtual_path.clone());
        let cancel = CancellationToken::new();
        {
            let mut active = inner.active.lock().unwrap_or_else(PoisonError::into_inner);
            if active.contains_key(&key) {
                return;
            }
            active.insert(
                key.clone(),
                ActiveUpload {
                    cancel: cancel.clone(),
                },
            );
        }
        inner.emit_state(&peer_username, &virtual_path, UploadStatus::Queued, None);
        match inner
            .perform_upload(&peer_username, &virtual_path, cancel)
            .await
        {
            Ok(()) => {}
            Err(UploadError::Denied(reason)) => {
                tracing::info!(
                    peer = %peer_username,
                    path = %virtual_path,
                    %reason,
                    "peer denied upload offer"
                );
            }
            Err(UploadError::Cancelled) => {
                tracing::info!(peer = %peer_username, path = %virtual_path, "upload cancelled");
                let _ = inner
                    .peer_manager
                    .send_peer_message(
                        &peer_username,
                        &PeerMessage::UploadFailed {
                            filename: virtual_path.clone(),
                        },
                    )
                    .await;
            }
            Err(UploadError::Other(error)) => {
                tracing::warn!(
                    peer = %peer_username,
                    path = %virtual_path,
                    error = %error,
                    "upload failed"
                );
                let _ = inner
                    .peer_manager
                    .send_peer_message(
                        &peer_username,
                        &PeerMessage::UploadFailed {
                            filename: virtual_path.clone(),
                        },
                    )
                    .await;
            }
        }
        inner
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key);
    }
}

impl UploadInner {
    fn next_token(&self) -> u32 {
        let token = self.next_token.fetch_add(1, Ordering::SeqCst);
        if token == 0 {
            self.next_token.fetch_add(1, Ordering::SeqCst)
        } else {
            token
        }
    }

    fn emit_state(&self, peer: &str, path: &str, status: UploadStatus, error: Option<String>) {
        self.bus.publish(AppEvent::SoulseekUploadStateChanged {
            username: peer.to_string(),
            remote_path: path.to_string(),
            status: status.as_str().to_string(),
            error,
        });
    }

    async fn finish_upload(
        &self,
        db_id: Option<i64>,
        peer: &str,
        path: &str,
        status: UploadStatus,
        uploaded_bytes: u64,
        error: Option<&str>,
    ) {
        let error_owned = error.map(str::to_string);
        self.emit_state(peer, path, status, error_owned);
        if let Some(id) = db_id
            && let Err(db_error) = self
                .db
                .update_soulseek_upload(id, status, uploaded_bytes, error)
                .await
        {
            tracing::warn!(error = %db_error, "failed to persist upload state");
        }
    }

    async fn perform_upload(
        &self,
        peer_username: &str,
        virtual_path: &str,
        cancel: CancellationToken,
    ) -> Result<(), UploadError> {
        let mut db_id: Option<i64> = None;
        let progress = Arc::new(StdMutex::new(0u64));
        let result = self
            .perform_upload_inner(
                peer_username,
                virtual_path,
                cancel,
                Arc::clone(&progress),
                &mut db_id,
            )
            .await;
        let uploaded = *progress.lock().unwrap_or_else(PoisonError::into_inner);
        match &result {
            Ok(()) => {}
            Err(UploadError::Denied(reason)) => {
                self.finish_upload(
                    db_id,
                    peer_username,
                    virtual_path,
                    UploadStatus::Denied,
                    uploaded,
                    Some(reason),
                )
                .await;
            }
            Err(UploadError::Cancelled) => {
                self.finish_upload(
                    db_id,
                    peer_username,
                    virtual_path,
                    UploadStatus::Cancelled,
                    uploaded,
                    None,
                )
                .await;
            }
            Err(UploadError::Other(error)) => {
                let message = error.to_string();
                self.finish_upload(
                    db_id,
                    peer_username,
                    virtual_path,
                    UploadStatus::Failed,
                    uploaded,
                    Some(&message),
                )
                .await;
            }
        }
        result
    }
    #[allow(clippy::too_many_lines)]
    async fn perform_upload_inner(
        &self,
        peer_username: &str,
        virtual_path: &str,
        cancel: CancellationToken,
        progress: Arc<StdMutex<u64>>,
        db_id: &mut Option<i64>,
    ) -> Result<(), UploadError> {
        let local_path = {
            self.shared_index
                .read()
                .await
                .resolve_virtual_path(virtual_path)
                .cloned()
        };
        let Some(local_path) = local_path else {
            return Err(UploadError::Other(CoreError::NotFound(format!(
                "shared file not found: {virtual_path}"
            ))));
        };
        let file_size = tokio::fs::metadata(&local_path).await?.len();
        let local_username = self
            .username
            .lock()
            .await
            .clone()
            .ok_or_else(|| CoreError::Network("not logged in to Soulseek".to_string()))?;
        let sender =
            self.outbound_tx.lock().await.clone().ok_or_else(|| {
                CoreError::Network("not connected to Soulseek server".to_string())
            })?;

        match self
            .db
            .create_soulseek_upload(peer_username, virtual_path, file_size)
            .await
        {
            Ok(record) => *db_id = Some(record.id),
            Err(error) => {
                tracing::warn!(error = %error, "failed to persist upload history entry");
            }
        }

        let token = self.next_token();
        let rx = self
            .peer_manager
            .register_transfer_response_waiter(token)
            .await;
        if let Some(id) = *db_id
            && let Err(error) = self
                .db
                .update_soulseek_upload(id, UploadStatus::Requesting, 0, None)
                .await
        {
            tracing::warn!(error = %error, "failed to persist upload state");
        }
        self.emit_state(peer_username, virtual_path, UploadStatus::Requesting, None);
        let request = PeerMessage::TransferRequest {
            direction: TRANSFER_DIRECTION_UPLOAD,
            token,
            filename: virtual_path.to_string(),
            size: file_size,
        };
        if let Err(error) = self
            .peer_manager
            .send_peer_message(peer_username, &request)
            .await
        {
            self.peer_manager
                .cancel_transfer_response_waiter(token)
                .await;
            return Err(UploadError::Other(error));
        }

        let response = tokio::select! {
            () = cancel.cancelled() => {
                self.peer_manager.cancel_transfer_response_waiter(token).await;
                return Err(UploadError::Cancelled);
            }
            result = self.peer_manager.await_transfer_response(token, rx, self.config.peer_request_timeout) => result?,
        };
        match response {
            PeerMessage::TransferResponse { allowed: true, .. } => {}
            PeerMessage::TransferResponse {
                allowed: false,
                reason,
                ..
            } => {
                return Err(UploadError::Denied(
                    reason.unwrap_or_else(|| "denied".to_string()),
                ));
            }
            other => {
                return Err(UploadError::Other(CoreError::Network(format!(
                    "unexpected response to upload offer: {other:?}"
                ))));
            }
        }

        let peer_addr = request_peer_address_via(
            &self.peer_address_waiters,
            &sender,
            peer_username,
            self.config.peer_address_timeout,
        )
        .await
        .ok();
        let stream = tokio::select! {
            () = cancel.cancelled() => {
                self.peer_manager.fail_pending_connection(token).await;
                return Err(UploadError::Cancelled);
            }
            result = self.peer_manager.open_outgoing_file_stream(
                &local_username,
                peer_username,
                peer_addr,
                token,
                self.config.direct_peer_timeout,
                self.config.pierce_timeout,
                &sender,
            ) => result?,
        };

        if let Some(id) = *db_id
            && let Err(error) = self
                .db
                .update_soulseek_upload(id, UploadStatus::Uploading, 0, None)
                .await
        {
            tracing::warn!(error = %error, "failed to persist upload state");
        }
        self.emit_state(peer_username, virtual_path, UploadStatus::Uploading, None);
        let bus = self.bus.clone();
        let peer = peer_username.to_string();
        let path = virtual_path.to_string();
        let progress_ref = Arc::clone(&progress);
        let transfer_cancel = cancel.clone();
        let upload_started = std::time::Instant::now();
        let result = upload_file_over_stream(
            stream,
            token,
            &local_path,
            transfer_cancel,
            Some(Arc::clone(&self.limiter)),
            move |update| {
                if let Ok(mut bytes) = progress_ref.lock() {
                    *bytes = update.uploaded_bytes;
                }
                bus.publish(AppEvent::SoulseekUploadProgress {
                    username: peer.clone(),
                    remote_path: path.clone(),
                    uploaded_bytes: update.uploaded_bytes,
                    total_bytes: update.total_bytes,
                    speed_bps: update.speed_bps,
                });
            },
        )
        .await;
        let uploaded = match result {
            Ok(bytes) => bytes,
            Err(error) => {
                if cancel.is_cancelled() {
                    return Err(UploadError::Cancelled);
                }
                return Err(UploadError::Other(error));
            }
        };
        if let Ok(mut bytes) = progress.lock() {
            *bytes = uploaded;
        }
        tracing::info!(
            peer = %peer_username,
            path = %virtual_path,
            bytes = uploaded,
            "upload completed"
        );
        self.finish_upload(
            *db_id,
            peer_username,
            virtual_path,
            UploadStatus::Completed,
            uploaded,
            None,
        )
        .await;
        // Report the average speed of the finished upload so the server refreshes our
        // speed statistics (and distributed parent eligibility).
        let speed = average_upload_speed(uploaded, upload_started.elapsed());
        if let Err(error) = sender.send(ServerMessage::SendUploadSpeed { speed }).await {
            tracing::debug!(error = %error, "failed to report upload speed to server");
        }
        Ok(())
    }
}

fn average_upload_speed(uploaded_bytes: u64, elapsed: std::time::Duration) -> u32 {
    if uploaded_bytes == 0 {
        return 0;
    }
    let elapsed_nanos = elapsed.as_nanos().max(1);
    let bytes_per_sec = u128::from(uploaded_bytes).saturating_mul(1_000_000_000) / elapsed_nanos;
    u32::try_from(bytes_per_sec).unwrap_or(u32::MAX).max(1)
}
