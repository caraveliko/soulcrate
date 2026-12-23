use crate::backoff::BackoffPolicy;
use crate::security::sanitize_remote_path;
use crate::transfer::{BandwidthLimiter, connect_file_stream, download_from_file_stream};
use soulcrate_core::{AppEvent, CoreError, CoreResult, DownloadStatus, EventBus};
use soulcrate_db::SqliteDb;
use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Scheduler limits and destination for Soulseek downloads.
#[derive(Debug, Clone)]
pub struct TransferSchedulerConfig {
    pub max_concurrent_downloads: usize,
    pub max_per_peer: usize,
    pub max_download_bps: Option<u64>,
    pub max_retries: u32,
    pub staging_root: PathBuf,
}

impl Default for TransferSchedulerConfig {
    fn default() -> Self {
        Self {
            max_concurrent_downloads: 4,
            max_per_peer: 1,
            max_download_bps: None,
            max_retries: 5,
            staging_root: PathBuf::from("./staging"),
        }
    }
}

/// Parameters describing one download attempt handed to a [`FileStreamOpener`].
#[derive(Debug, Clone)]
pub struct FileStreamRequest {
    pub peer_username: String,
    pub remote_path: String,
    pub total_bytes: u64,
    pub cancel: CancellationToken,
}

/// An `F` data stream ready for streaming, together with the announced file size.
#[derive(Debug)]
pub struct OpenedFileStream {
    pub stream: TcpStream,
    /// Size announced by the uploader in `TransferRequest` (`0` when unknown).
    pub file_size: u64,
}

/// Opens an `F` data stream for a download attempt. The uploader's
/// `FileTransferInit` token must already be consumed when the future resolves.
pub type FileStreamOpener = Arc<
    dyn Fn(FileStreamRequest) -> Pin<Box<dyn Future<Output = CoreResult<OpenedFileStream>> + Send>>
        + Send
        + Sync,
>;

/// Schedules concurrent Soulseek downloads with global + per-peer concurrency limits,
/// optional bandwidth capping, path-traversal sanitization, and automatic
/// `.soulcrate.part` retries with resume.
pub struct TransferScheduler {
    config: TransferSchedulerConfig,
    global_sem: Arc<Semaphore>,
    per_peer_active: Arc<Mutex<HashMap<String, usize>>>,
    limiter: Option<Arc<BandwidthLimiter>>,
    backoff: BackoffPolicy,
    db: SqliteDb,
    bus: EventBus,
}

impl TransferScheduler {
    #[must_use]
    pub fn new(config: TransferSchedulerConfig, db: SqliteDb, bus: EventBus) -> Self {
        let global_sem = Arc::new(Semaphore::new(config.max_concurrent_downloads.max(1)));
        let limiter = config
            .max_download_bps
            .map(|bps| Arc::new(BandwidthLimiter::new(bps)));
        Self {
            config,
            global_sem,
            per_peer_active: Arc::new(Mutex::new(HashMap::new())),
            limiter,
            backoff: BackoffPolicy::new(Duration::from_millis(50), Duration::from_secs(10)),
            db,
            bus,
        }
    }

    #[must_use]
    pub fn config(&self) -> &TransferSchedulerConfig {
        &self.config
    }

    async fn acquire_peer_slot(
        &self,
        peer_username: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<()> {
        let max_per = self.config.max_per_peer.max(1);
        loop {
            if cancel.is_cancelled() {
                return Err(CoreError::Network("download cancelled".to_string()));
            }
            {
                let mut map = self.per_peer_active.lock().await;
                let active = map.entry(peer_username.to_string()).or_insert(0);
                if *active < max_per {
                    *active += 1;
                    return Ok(());
                }
            }
            tokio::select! {
                () = cancel.cancelled() => {
                    return Err(CoreError::Network("download cancelled".to_string()));
                }
                () = tokio::time::sleep(Duration::from_millis(25)) => {}
            }
        }
    }

    async fn release_peer_slot(&self, peer_username: &str) {
        let mut map = self.per_peer_active.lock().await;
        if let Some(cnt) = map.get_mut(peer_username) {
            *cnt = cnt.saturating_sub(1);
            if *cnt == 0 {
                map.remove(peer_username);
            }
        }
    }

    /// Runs a download whose `F` streams are produced by `opener` on every attempt.
    #[allow(clippy::too_many_arguments)]
    pub async fn schedule_download_with_opener(
        &self,
        opener: FileStreamOpener,
        download_id: Uuid,
        batch_id: Option<String>,
        peer_username: &str,
        remote_path: &str,
        total_bytes: u64,
        cancel: CancellationToken,
    ) -> CoreResult<PathBuf> {
        let dst_path = sanitize_remote_path(remote_path, &self.config.staging_root)?;

        let _global_permit = tokio::select! {
            () = cancel.cancelled() => {
                return Err(CoreError::Network("download cancelled".to_string()));
            }
            permit = Arc::clone(&self.global_sem).acquire_owned() => {
                permit.map_err(|_| CoreError::Internal("scheduler semaphore closed".to_string()))?
            }
        };

        self.acquire_peer_slot(peer_username, &cancel).await?;

        let mut last_err = None;
        for attempt in 0..=self.config.max_retries {
            if cancel.is_cancelled() {
                last_err = Some(CoreError::Network("download cancelled".to_string()));
                break;
            }

            let request = FileStreamRequest {
                peer_username: peer_username.to_string(),
                remote_path: remote_path.to_string(),
                total_bytes,
                cancel: cancel.clone(),
            };

            let attempt_result = {
                let opener = Arc::clone(&opener);
                async {
                    let file_stream = opener(request).await?;
                    let effective_total = if file_stream.file_size > 0 {
                        file_stream.file_size
                    } else {
                        total_bytes
                    };
                    download_from_file_stream(
                        download_id,
                        batch_id.clone(),
                        peer_username,
                        remote_path,
                        effective_total,
                        &dst_path,
                        file_stream.stream,
                        &self.db,
                        &self.bus,
                        cancel.clone(),
                        self.limiter.clone(),
                    )
                    .await
                }
                .await
            };

            match attempt_result {
                Ok(path) => {
                    self.release_peer_slot(peer_username).await;
                    return Ok(path);
                }
                Err(error) => {
                    last_err = Some(error);
                    if cancel.is_cancelled() || attempt >= self.config.max_retries {
                        break;
                    }
                    let delay = self.backoff.delay_for_attempt(attempt);
                    tokio::select! {
                        () = cancel.cancelled() => break,
                        () = tokio::time::sleep(delay) => {}
                    }
                }
            }
        }

        self.release_peer_slot(peer_username).await;

        let error = last_err.unwrap_or_else(|| CoreError::Network("download failed".to_string()));
        let status = if cancel.is_cancelled() {
            DownloadStatus::Cancelled
        } else {
            DownloadStatus::Failed
        };
        let (downloaded, resume) = match self.db.get_download(download_id).await {
            Ok(Some(record)) => (record.downloaded_bytes, record.resume_offset_bytes),
            _ => (0, 0),
        };
        let _ = self
            .db
            .update_download_progress(download_id, downloaded, resume, status)
            .await;
        let error_text = error.to_string();
        let _ = self
            .db
            .set_download_status(download_id, status, Some(&error_text))
            .await;
        self.bus.publish(AppEvent::DownloadStateChanged {
            download_id,
            status,
            error: Some(error_text),
        });
        Err(error)
    }

    /// Schedules a download against a peer `F` endpoint that is reachable directly at
    /// `peer_addr` (the uploader sends `FileTransferInit` with `token` first).
    #[allow(clippy::too_many_arguments)]
    pub async fn schedule_download(
        &self,
        download_id: Uuid,
        batch_id: Option<String>,
        peer_username: &str,
        remote_path: &str,
        peer_addr: SocketAddr,
        token: u32,
        total_bytes: u64,
        cancel: CancellationToken,
    ) -> CoreResult<PathBuf> {
        let opener: FileStreamOpener = Arc::new(move |_request| {
            Box::pin(async move {
                let stream = connect_file_stream(peer_addr, token).await?;
                Ok(OpenedFileStream {
                    stream,
                    file_size: total_bytes,
                })
            })
        });
        self.schedule_download_with_opener(
            opener,
            download_id,
            batch_id,
            peer_username,
            remote_path,
            total_bytes,
            cancel,
        )
        .await
    }
}
