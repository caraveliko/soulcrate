use crate::protocol::{read_raw_u32, read_raw_u64, write_raw_u32, write_raw_u64};
use chrono::Utc;
use soulcrate_core::{AppEvent, CoreError, CoreResult, DownloadRecord, DownloadStatus, EventBus};
use soulcrate_db::SqliteDb;
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Interval between persisted progress updates while streaming a download.
const DB_PROGRESS_INTERVAL: Duration = Duration::from_secs(2);
/// Interval between `DownloadProgress` events while streaming a download.
const EVENT_PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// Timeout for the `FileTransferInit` token exchange on an `F` connection.
const FILE_INIT_TIMEOUT: Duration = Duration::from_secs(20);

fn part_file_path(dst: &Path) -> PathBuf {
    let mut os = dst.as_os_str().to_os_string();
    os.push(".soulcrate.part");
    PathBuf::from(os)
}

/// EWMA throughput estimator over >= 100ms sampling windows.
#[derive(Debug)]
pub struct SpeedMeter {
    last_sample_at: Instant,
    bytes_since_sample: u64,
    ewma_bps: f64,
}

impl Default for SpeedMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeedMeter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            last_sample_at: Instant::now(),
            bytes_since_sample: 0,
            ewma_bps: 0.0,
        }
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub fn record(&mut self, bytes: u64) -> u64 {
        self.bytes_since_sample = self.bytes_since_sample.saturating_add(bytes);
        let elapsed = self.last_sample_at.elapsed();
        if elapsed >= Duration::from_millis(100) {
            let secs = elapsed.as_secs_f64().max(0.001);
            let instant_bps = (self.bytes_since_sample as f64) / secs;
            if self.ewma_bps <= 0.0 {
                self.ewma_bps = instant_bps;
            } else {
                self.ewma_bps = 0.3 * instant_bps + 0.7 * self.ewma_bps;
            }
            self.bytes_since_sample = 0;
            self.last_sample_at = Instant::now();
        }
        self.ewma_bps.max(0.0) as u64
    }
}

/// Async token-bucket bandwidth limiter (`bytes/sec`).
///
/// A rate of `0` disables throttling (unlimited). The rate can be changed at runtime via
/// [`BandwidthLimiter::set_rate`].
#[derive(Debug)]
pub struct BandwidthLimiter {
    max_bytes_per_sec: AtomicU64,
    state: Mutex<TokenBucketState>,
}

#[derive(Debug)]
struct TokenBucketState {
    tokens: f64,
    last_refill: Instant,
}

fn normalized_rate(max_bytes_per_sec: u64) -> u64 {
    if max_bytes_per_sec == 0 {
        0
    } else {
        max_bytes_per_sec.max(1024)
    }
}

impl BandwidthLimiter {
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn new(max_bytes_per_sec: u64) -> Self {
        let rate = normalized_rate(max_bytes_per_sec);
        Self {
            max_bytes_per_sec: AtomicU64::new(rate),
            state: Mutex::new(TokenBucketState {
                tokens: rate as f64,
                last_refill: Instant::now(),
            }),
        }
    }

    /// Changes the cap at runtime (`0` = unlimited).
    #[allow(clippy::cast_precision_loss)]
    pub fn set_rate(&self, max_bytes_per_sec: u64) {
        let rate = normalized_rate(max_bytes_per_sec);
        let previous = self.max_bytes_per_sec.swap(rate, Ordering::SeqCst);
        if previous != rate {
            // Clamp the stored bucket lazily on next consume; resetting avoids stale
            // permits when the rate changes dramatically.
            if let Ok(mut st) = self.state.try_lock() {
                st.tokens = rate as f64;
                st.last_refill = Instant::now();
            }
        }
    }

    /// Returns the current cap in bytes/sec (`0` = unlimited).
    #[must_use]
    pub fn rate(&self) -> u64 {
        self.max_bytes_per_sec.load(Ordering::SeqCst)
    }

    #[allow(clippy::cast_precision_loss)]
    pub async fn consume(&self, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let raw_rate = self.max_bytes_per_sec.load(Ordering::SeqCst);
        if raw_rate == 0 {
            return;
        }
        let wait_dur = {
            let mut st = self.state.lock().await;
            let now = Instant::now();
            let elapsed = now.duration_since(st.last_refill).as_secs_f64();
            let rate = raw_rate as f64;
            st.tokens = (st.tokens + elapsed * rate).min(rate);
            st.last_refill = now;
            st.tokens -= bytes as f64;
            if st.tokens < 0.0 {
                Duration::from_secs_f64((-st.tokens) / rate)
            } else {
                Duration::ZERO
            }
        };
        if !wait_dur.is_zero() {
            tokio::time::sleep(wait_dur).await;
        }
    }
}
#[allow(clippy::too_many_arguments)]
async fn prepare_download_record(
    db: &SqliteDb,
    download_id: Uuid,
    batch_id: Option<String>,
    peer_username: &str,
    remote_path: &str,
    part_path: &Path,
    total_bytes: u64,
    existing_offset: u64,
) -> CoreResult<DownloadRecord> {
    let now = Utc::now();
    let mut record = db
        .get_download(download_id)
        .await?
        .unwrap_or_else(|| DownloadRecord {
            id: download_id,
            batch_id: batch_id.clone(),
            soulseek_username: peer_username.to_string(),
            remote_path: remote_path.to_string(),
            staging_path: None,
            total_bytes: 0,
            downloaded_bytes: 0,
            resume_offset_bytes: 0,
            status: DownloadStatus::Queued,
            priority: 0,
            retry_count: 0,
            max_retries: 5,
            next_retry_at: None,
            error_message: None,
            conversion_profile: None,
            album_id: None,
            created_at: now,
            updated_at: now,
        });
    if record.batch_id.is_none() {
        record.batch_id = batch_id;
    }
    record.soulseek_username = peer_username.to_string();
    record.remote_path = remote_path.to_string();
    record.staging_path = Some(part_path.to_string_lossy().into_owned());
    record.total_bytes = i64::try_from(total_bytes).unwrap_or(0);
    record.downloaded_bytes = i64::try_from(existing_offset).unwrap_or(0);
    record.resume_offset_bytes = i64::try_from(existing_offset).unwrap_or(0);
    record.status = DownloadStatus::Downloading;
    record.error_message = None;
    record.updated_at = now;
    db.upsert_download(&record).await?;
    Ok(record)
}

async fn finish_with_state(
    db: &SqliteDb,
    bus: &EventBus,
    download_id: Uuid,
    downloaded: u64,
    status: DownloadStatus,
    error: Option<String>,
) -> CoreResult<()> {
    let offset = i64::try_from(downloaded).unwrap_or(0);
    db.update_download_progress(download_id, offset, offset, status)
        .await?;
    bus.publish(AppEvent::DownloadStateChanged {
        download_id,
        status,
        error,
    });
    Ok(())
}

/// Streams file data from an established `F` connection into `<dst>.soulcrate.part`.
///
/// The uploader's `FileTransferInit` token must already have been consumed (see
/// [`crate::PeerManager::request_download_over_peer_stream`] and
/// [`download_from_peer_with_limits`]). This function replies with `FileOffset`
/// (the current size of the partial file, for resuming) and then drains the stream
/// until `total_bytes` are received.
///
/// On success the `.part` file is atomically renamed to `dst` and the download is
/// persisted with status `Staging`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub async fn download_from_file_stream(
    download_id: Uuid,
    batch_id: Option<String>,
    peer_username: &str,
    remote_path: &str,
    total_bytes: u64,
    dst_path: &Path,
    mut stream: TcpStream,
    db: &SqliteDb,
    bus: &EventBus,
    cancel: CancellationToken,
    limiter: Option<Arc<BandwidthLimiter>>,
) -> CoreResult<PathBuf> {
    if let Some(parent) = dst_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part_path = part_file_path(dst_path);

    let mut existing_offset = if part_path.exists() {
        tokio::fs::metadata(&part_path).await?.len()
    } else {
        0
    };
    // Restart from scratch when the partial file is larger than the expected size
    // (e.g. the remote file changed or the cached size is stale).
    if total_bytes > 0 && existing_offset > total_bytes {
        existing_offset = 0;
        let _ = tokio::fs::remove_file(&part_path).await;
    }

    prepare_download_record(
        db,
        download_id,
        batch_id,
        peer_username,
        remote_path,
        &part_path,
        total_bytes,
        existing_offset,
    )
    .await?;
    bus.publish(AppEvent::DownloadStateChanged {
        download_id,
        status: DownloadStatus::Downloading,
        error: None,
    });

    write_raw_u64(&mut stream, existing_offset).await?;

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&part_path)
        .await?;

    let mut downloaded = existing_offset;
    let mut buf = vec![0u8; 64 * 1024];
    let mut meter = SpeedMeter::new();
    let mut last_event = Instant::now();
    let mut last_db_update = Instant::now();

    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                // The scheduler owns the terminal status (`Cancelled`); avoid overwriting it
                // with an intermediate `Paused` state.
                file.flush().await?;
                drop(file);
                return Err(CoreError::Network("download cancelled".to_string()));
            }
            read_res = stream.read(&mut buf) => {
                let n = read_res?;
                if n == 0 {
                    break;
                }
                if total_bytes > 0 && downloaded.saturating_add(n as u64) > total_bytes {
                    let _ = file.flush().await;
                    return Err(CoreError::PolicyViolation(format!(
                        "peer sent more data than the expected {total_bytes} bytes"
                    )));
                }
                if let Some(ref lim) = limiter {
                    lim.consume(n as u64).await;
                }
                file.write_all(&buf[..n]).await?;
                downloaded += n as u64;
                let speed_bps = meter.record(n as u64);

                if last_event.elapsed() >= EVENT_PROGRESS_INTERVAL {
                    last_event = Instant::now();
                    bus.publish(AppEvent::DownloadProgress {
                        download_id,
                        downloaded_bytes: downloaded,
                        total_bytes,
                        speed_bps,
                    });
                }
                if last_db_update.elapsed() >= DB_PROGRESS_INTERVAL {
                    last_db_update = Instant::now();
                    let offset = i64::try_from(downloaded).unwrap_or(0);
                    let _ = db
                        .update_download_progress(
                            download_id,
                            offset,
                            offset,
                            DownloadStatus::Downloading,
                        )
                        .await;
                }
            }
        }
    }

    file.flush().await?;
    file.sync_all().await?;
    drop(file);

    bus.publish(AppEvent::DownloadProgress {
        download_id,
        downloaded_bytes: downloaded,
        total_bytes,
        speed_bps: meter.record(0),
    });

    if total_bytes > 0 && downloaded < total_bytes {
        finish_with_state(
            db,
            bus,
            download_id,
            downloaded,
            DownloadStatus::Paused,
            Some("peer closed before transfer completed".to_string()),
        )
        .await?;
        return Err(CoreError::Network(
            "peer closed before transfer completed".to_string(),
        ));
    }

    tokio::fs::rename(&part_path, dst_path).await?;
    if let Err(error) = db
        .update_download_staging_path(download_id, &dst_path.to_string_lossy())
        .await
    {
        tracing::debug!(%download_id, error = %error, "failed to persist final staging path");
    }
    finish_with_state(
        db,
        bus,
        download_id,
        downloaded,
        DownloadStatus::Staging,
        None,
    )
    .await?;

    Ok(dst_path.to_path_buf())
}
/// Progress snapshot of an upload served to a peer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UploadProgress {
    pub uploaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
}

/// Serves a local file over an established `F` connection (uploader role).
///
/// Protocol handshake: the uploader sends `FileTransferInit` (4-byte token), the downloader
/// replies with `FileOffset` (8-byte resume offset), then the file bytes are streamed from
/// that offset. The downloader closes the connection once all bytes are received.
#[allow(clippy::too_many_arguments)]
pub async fn upload_file_over_stream(
    mut stream: TcpStream,
    token: u32,
    source_path: &Path,
    cancel: CancellationToken,
    limiter: Option<Arc<BandwidthLimiter>>,
    mut on_progress: impl FnMut(UploadProgress),
) -> CoreResult<u64> {
    let file_size = tokio::fs::metadata(source_path).await?.len();
    write_raw_u32(&mut stream, token).await?;

    let offset = tokio::time::timeout(FILE_INIT_TIMEOUT, read_raw_u64(&mut stream))
        .await
        .map_err(|_| {
            CoreError::Network("timeout waiting for FileOffset from downloader".to_string())
        })??;
    if offset > file_size {
        return Err(CoreError::PolicyViolation(format!(
            "downloader requested offset {offset} beyond file size {file_size}"
        )));
    }

    let mut file = tokio::fs::File::open(source_path).await?;
    file.seek(SeekFrom::Start(offset)).await?;

    let mut uploaded = offset;
    let mut buf = vec![0u8; 64 * 1024];
    let mut meter = SpeedMeter::new();
    let mut last_event = Instant::now();

    loop {
        if cancel.is_cancelled() {
            return Err(CoreError::Network("upload cancelled".to_string()));
        }
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if let Some(ref lim) = limiter {
            lim.consume(n as u64).await;
        }
        stream.write_all(&buf[..n]).await?;
        uploaded += n as u64;
        let speed_bps = meter.record(n as u64);
        if last_event.elapsed() >= EVENT_PROGRESS_INTERVAL {
            last_event = Instant::now();
            on_progress(UploadProgress {
                uploaded_bytes: uploaded,
                total_bytes: file_size,
                speed_bps,
            });
        }
    }

    stream.flush().await?;
    on_progress(UploadProgress {
        uploaded_bytes: uploaded,
        total_bytes: file_size,
        speed_bps: 0,
    });

    // The downloader closes the F connection after receiving all bytes; wait briefly so
    // the final packets are drained before the socket is dropped.
    let mut drain = [0u8; 1];
    let _ = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut drain)).await;

    Ok(uploaded)
}

/// Opens a raw `F` connection to `peer_addr`, consumes the uploader's
/// `FileTransferInit` token and validates it against `expected_token`.
pub async fn connect_file_stream(
    peer_addr: SocketAddr,
    expected_token: u32,
) -> CoreResult<TcpStream> {
    let mut stream = tokio::time::timeout(FILE_INIT_TIMEOUT, TcpStream::connect(peer_addr))
        .await
        .map_err(|_| CoreError::Network(format!("timeout connecting to {peer_addr}")))??;
    let _ = stream.set_nodelay(true);
    let token = tokio::time::timeout(FILE_INIT_TIMEOUT, read_raw_u32(&mut stream))
        .await
        .map_err(|_| {
            CoreError::Network(format!(
                "timeout waiting for FileTransferInit from {peer_addr}"
            ))
        })??;
    if token != expected_token {
        return Err(CoreError::Network(format!(
            "unexpected file transfer token: expected {expected_token}, got {token}"
        )));
    }
    Ok(stream)
}

/// Connects to an already-negotiated `F` endpoint and streams the file into
/// `<dst>.soulcrate.part` with optional bandwidth limiting and resume support.
#[allow(clippy::too_many_arguments)]
pub async fn download_from_peer_with_limits(
    download_id: Uuid,
    batch_id: Option<String>,
    peer_username: &str,
    remote_path: &str,
    peer_addr: SocketAddr,
    token: u32,
    total_bytes: u64,
    dst_path: &Path,
    db: &SqliteDb,
    bus: &EventBus,
    cancel: CancellationToken,
    limiter: Option<Arc<BandwidthLimiter>>,
) -> CoreResult<PathBuf> {
    let stream = connect_file_stream(peer_addr, token).await?;
    download_from_file_stream(
        download_id,
        batch_id,
        peer_username,
        remote_path,
        total_bytes,
        dst_path,
        stream,
        db,
        bus,
        cancel,
        limiter,
    )
    .await
}

/// Streams a file from a Soulseek peer `F` connection into `<dst>.soulcrate.part`,
/// resuming from the existing byte offset if present, persisting progress to SQLite,
/// and atomically renaming to `dst` on completion.
#[allow(clippy::too_many_arguments)]
pub async fn download_from_peer_addr(
    download_id: Uuid,
    batch_id: Option<String>,
    peer_username: &str,
    remote_path: &str,
    peer_addr: SocketAddr,
    token: u32,
    total_bytes: u64,
    dst_path: &Path,
    db: &SqliteDb,
    bus: &EventBus,
    cancel: CancellationToken,
) -> CoreResult<PathBuf> {
    download_from_peer_with_limits(
        download_id,
        batch_id,
        peer_username,
        remote_path,
        peer_addr,
        token,
        total_bytes,
        dst_path,
        db,
        bus,
        cancel,
        None,
    )
    .await
}
