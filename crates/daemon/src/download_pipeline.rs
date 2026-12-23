//! Download → ingestion pipeline service.
//!
//! Watches `DownloadStateChanged` events and, once every download of a batch has reached a
//! terminal state with at least one file in `Staging`, runs [`PipelineOrchestrator`] on the
//! batch's isolated staging directory. It also resumes pending staged batches on startup
//! and completes (or rejects) batches whose manual review was resolved.

use crate::pipeline::PipelineOrchestrator;
use soulcrate_converter::FfmpegConverter;
use soulcrate_core::{
    AppEvent, AudioConverter, CoreError, CoreResult, DEFAULT_PATH_TEMPLATE, DownloadRecord,
    DownloadStatus, DuplicatePolicy, EventBus, FileOrganizer, LibraryRepository,
    LossyToLosslessPolicy, MetadataStore, PipelineConfig, PipelineOutcome,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LibraryOrganizer, LoftyMetadataStore};
use soulcrate_tagger::AutoTagger;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const SETTING_LIBRARY_ROOT: &str = "soulseek_library_root";
const SETTING_PATH_TEMPLATE: &str = "soulseek_path_template";
const BATCHES_DIR: &str = ".soulcrate-batches";

struct Inner {
    db: SqliteDb,
    bus: EventBus,
    orchestrator: Arc<PipelineOrchestrator>,
    staging_root: PathBuf,
    active_batches: Mutex<HashSet<String>>,
}

/// Background service wiring Soulseek downloads into the ingestion pipeline.
#[derive(Clone)]
pub struct DownloadPipelineService {
    inner: Arc<Inner>,
}

impl DownloadPipelineService {
    /// Builds the service, creating the converter/organizer used by the pipeline.
    #[must_use]
    pub fn new(
        db: SqliteDb,
        bus: EventBus,
        tagger: Arc<AutoTagger>,
        staging_root: PathBuf,
    ) -> Self {
        let repo: Arc<dyn LibraryRepository> = Arc::new(db.clone());
        let metadata: Arc<dyn MetadataStore> = Arc::new(LoftyMetadataStore);
        let converter: Arc<dyn AudioConverter> = Arc::new(FfmpegConverter::new(bus.clone()));
        let organizer: Arc<dyn FileOrganizer> =
            Arc::new(LibraryOrganizer::new(repo, metadata, bus.clone()));
        let orchestrator = Arc::new(PipelineOrchestrator::new(
            db.clone(),
            converter,
            tagger,
            organizer,
        ));
        Self {
            inner: Arc::new(Inner {
                db,
                bus,
                orchestrator,
                staging_root,
                active_batches: Mutex::new(HashSet::new()),
            }),
        }
    }

    /// Runs the event loop forever: resumes pending staged batches and processes batches as
    /// soon as their downloads complete.
    pub async fn run(self: Arc<Self>) {
        if let Err(error) = self.scan_pending_batches().await {
            tracing::warn!(error = %error, "initial staged download scan failed");
        }
        let mut rx = self.inner.bus.subscribe();
        loop {
            match rx.recv().await {
                Ok(AppEvent::DownloadStateChanged { download_id, .. }) => {
                    let this = Arc::clone(&self);
                    tokio::spawn(async move {
                        if let Err(error) = this.on_download_state_changed(download_id).await {
                            tracing::warn!(%download_id, error = %error, "download pipeline scheduling failed");
                        }
                    });
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }

    async fn on_download_state_changed(&self, download_id: Uuid) -> CoreResult<()> {
        let Some(record) = self.inner.db.get_download(download_id).await? else {
            return Ok(());
        };
        if let Some(batch_id) = record.batch_id {
            self.try_schedule_batch(&batch_id).await;
        }
        Ok(())
    }
    /// Scans the download table and schedules every batch that has staged files ready.
    pub async fn scan_pending_batches(&self) -> CoreResult<usize> {
        let downloads = self.inner.db.list_downloads().await?;
        let mut batch_ids: HashSet<String> = HashSet::new();
        for dl in &downloads {
            if dl.status == DownloadStatus::Staging
                && let Some(batch_id) = &dl.batch_id
            {
                batch_ids.insert(batch_id.clone());
            }
        }
        let mut scheduled = 0usize;
        for batch_id in batch_ids {
            if self.try_schedule_batch(&batch_id).await {
                scheduled += 1;
            }
        }
        Ok(scheduled)
    }

    async fn try_schedule_batch(&self, batch_id: &str) -> bool {
        {
            let active = self.inner.active_batches.lock().await;
            if active.contains(batch_id) {
                return false;
            }
        }
        let Ok(downloads) = self.inner.db.list_downloads_by_batch(batch_id).await else {
            return false;
        };
        if downloads.is_empty() {
            return false;
        }
        // Wait until every download of the batch has settled (a paused download may still be
        // retrying inside the scheduler).
        let still_running = downloads.iter().any(|dl| {
            matches!(
                dl.status,
                DownloadStatus::Queued
                    | DownloadStatus::Connecting
                    | DownloadStatus::Downloading
                    | DownloadStatus::Paused
                    | DownloadStatus::Splitting
                    | DownloadStatus::Matching
                    | DownloadStatus::Converting
                    | DownloadStatus::Importing
            )
        });
        if still_running {
            return false;
        }
        let has_staged = downloads
            .iter()
            .any(|dl| dl.status == DownloadStatus::Staging);
        if !has_staged {
            return false;
        }
        {
            let mut active = self.inner.active_batches.lock().await;
            if !active.insert(batch_id.to_string()) {
                return false;
            }
        }
        let this = self.clone();
        let batch_id_owned = batch_id.to_string();
        tokio::spawn(async move {
            this.run_batch(batch_id_owned).await;
        });
        true
    }
    async fn run_batch(&self, batch_id: String) {
        if let Err(error) = self.process_batch_inner(&batch_id).await {
            tracing::warn!(%batch_id, error = %error, "download batch pipeline failed");
            let _ = self
                .fail_open_downloads(&batch_id, &error.to_string())
                .await;
            self.inner.bus.publish(AppEvent::SystemError {
                component: "soulseek-pipeline".to_string(),
                message: format!("batch {batch_id}: {error}"),
            });
        }
        self.inner.active_batches.lock().await.remove(&batch_id);
    }

    async fn process_batch_inner(&self, batch_id: &str) -> CoreResult<()> {
        let downloads = self.inner.db.list_downloads_by_batch(batch_id).await?;
        let staged: Vec<DownloadRecord> = downloads
            .into_iter()
            .filter(|dl| dl.status == DownloadStatus::Staging)
            .collect();
        if staged.is_empty() {
            return Ok(());
        }
        let config = self.resolve_config().await?;
        let batch_dir = self.prepare_batch_dir(batch_id, &staged).await?;
        let outcome = self
            .inner
            .orchestrator
            .process_batch(batch_id, &batch_dir, &config, CancellationToken::new())
            .await?;
        self.apply_outcome(batch_id, &staged, &batch_dir, &outcome)
            .await
    }

    /// Moves the batch's staged files into an isolated directory under the staging root so
    /// the pipeline never mixes files from different batches or unrelated staging content.
    async fn prepare_batch_dir(
        &self,
        batch_id: &str,
        staged: &[DownloadRecord],
    ) -> CoreResult<PathBuf> {
        let safe_id: String = batch_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let safe_id = if safe_id.is_empty() {
            "batch".to_string()
        } else {
            safe_id
        };
        let batch_dir = self.inner.staging_root.join(BATCHES_DIR).join(safe_id);
        tokio::fs::create_dir_all(&batch_dir).await?;

        let mut used_names: HashSet<String> = HashSet::new();
        let mut handled_dirs: HashSet<PathBuf> = HashSet::new();
        for (idx, record) in staged.iter().enumerate() {
            let Some(raw_path) = record.staging_path.as_deref() else {
                continue;
            };
            let Some(src) = resolve_staged_file(Path::new(raw_path)) else {
                tracing::debug!(
                    download_id = %record.id,
                    path = raw_path,
                    "staged file missing; skipping from batch"
                );
                continue;
            };
            move_into_batch(&src, &batch_dir, &mut used_names, format!("track-{idx:02}")).await?;
            // Sidecar CUE sheets (for FLAC+CUE images) travel with their audio file.
            if let Some(parent) = src.parent()
                && handled_dirs.insert(parent.to_path_buf())
            {
                let mut entries = tokio::fs::read_dir(parent).await?;
                while let Some(entry) = entries.next_entry().await? {
                    let path = entry.path();
                    let is_cue = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("cue"));
                    if is_cue && path.is_file() {
                        move_into_batch(
                            &path,
                            &batch_dir,
                            &mut used_names,
                            format!("sidecar-{idx:02}"),
                        )
                        .await?;
                    }
                }
            }
        }
        Ok(batch_dir)
    }
    async fn apply_outcome(
        &self,
        _batch_id: &str,
        staged: &[DownloadRecord],
        work_dir: &Path,
        outcome: &PipelineOutcome,
    ) -> CoreResult<()> {
        match outcome {
            PipelineOutcome::Imported(_) => {
                self.set_staged_status(staged, DownloadStatus::Completed, None)
                    .await?;
                self.cleanup_batch_dir(work_dir).await;
                Ok(())
            }
            PipelineOutcome::NeedsReview { .. } => {
                self.set_staged_status(
                    staged,
                    DownloadStatus::NeedsReview,
                    Some("Revisión manual requerida"),
                )
                .await
            }
            PipelineOutcome::NoMatches => {
                self.set_staged_status(
                    staged,
                    DownloadStatus::NeedsReview,
                    Some("Sin coincidencias en Discogs; revisa las etiquetas"),
                )
                .await
            }
        }
    }

    async fn set_staged_status(
        &self,
        downloads: &[DownloadRecord],
        status: DownloadStatus,
        error: Option<&str>,
    ) -> CoreResult<()> {
        for dl in downloads {
            self.inner
                .db
                .set_download_status(dl.id, status, error)
                .await?;
            self.inner.bus.publish(AppEvent::DownloadStateChanged {
                download_id: dl.id,
                status,
                error: error.map(str::to_string),
            });
        }
        Ok(())
    }

    /// Marks staged/needs-review downloads of a batch as failed (pipeline error or rejected).
    async fn fail_open_downloads(&self, batch_id: &str, error: &str) -> CoreResult<()> {
        let downloads = self.inner.db.list_downloads_by_batch(batch_id).await?;
        let pending: Vec<DownloadRecord> = downloads
            .into_iter()
            .filter(|dl| {
                matches!(
                    dl.status,
                    DownloadStatus::Staging | DownloadStatus::NeedsReview
                )
            })
            .collect();
        self.set_staged_status(&pending, DownloadStatus::Failed, Some(error))
            .await
    }

    async fn cleanup_batch_dir(&self, work_dir: &Path) {
        if let Some(root) = batch_root_for(&self.inner.staging_root, work_dir)
            && let Err(error) = tokio::fs::remove_dir_all(&root).await
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!(error = %error, path = %root.display(), "failed to clean pipeline batch directory");
        }
    }
    /// Resolves a manual review item. Approval continues the pipeline with the selected
    /// release (tagging, conversion if configured, import); rejection fails the batch.
    pub async fn resolve_review(
        &self,
        review_id: Uuid,
        status: &str,
        selected_release_id: Option<i64>,
    ) -> CoreResult<()> {
        let review = self
            .inner
            .db
            .get_review(review_id)
            .await?
            .ok_or_else(|| CoreError::NotFound(format!("review {review_id} not found")))?;
        self.inner
            .db
            .resolve_review(review_id, status, selected_release_id)
            .await?;

        if status != "approved" {
            self.fail_open_downloads(&review.batch_id, "Revisión manual rechazada")
                .await?;
            return Ok(());
        }

        let Some(release_id) = selected_release_id else {
            return Err(CoreError::InvalidInput(
                "selected_release_id is required to approve a review".to_string(),
            ));
        };
        let release_id = u64::try_from(release_id)
            .map_err(|_| CoreError::InvalidInput(format!("invalid release id {release_id}")))?;
        let work_dir = PathBuf::from(&review.staging_dir);
        if !work_dir.is_dir() {
            tracing::debug!(
                %review_id,
                path = %work_dir.display(),
                "review staging directory missing; skipping pipeline continuation"
            );
            return Ok(());
        }
        {
            let mut active = self.inner.active_batches.lock().await;
            if active.contains(&review.batch_id) {
                return Ok(());
            }
            active.insert(review.batch_id.clone());
        }
        let this = self.clone();
        let batch_id = review.batch_id.clone();
        tokio::spawn(async move {
            if let Err(error) = this
                .process_review_batch(&batch_id, &work_dir, release_id)
                .await
            {
                tracing::warn!(%batch_id, error = %error, "reviewed batch import failed");
                let _ = this
                    .fail_open_downloads(&batch_id, &error.to_string())
                    .await;
                this.inner.bus.publish(AppEvent::SystemError {
                    component: "soulseek-pipeline".to_string(),
                    message: format!("batch {batch_id}: {error}"),
                });
            }
            this.inner.active_batches.lock().await.remove(&batch_id);
        });
        Ok(())
    }
    async fn process_review_batch(
        &self,
        batch_id: &str,
        work_dir: &Path,
        release_id: u64,
    ) -> CoreResult<()> {
        let downloads = self.inner.db.list_downloads_by_batch(batch_id).await?;
        let staged: Vec<DownloadRecord> = downloads
            .into_iter()
            .filter(|dl| {
                matches!(
                    dl.status,
                    DownloadStatus::Staging | DownloadStatus::NeedsReview
                )
            })
            .collect();
        if staged.is_empty() {
            return Ok(());
        }
        let config = self.resolve_config().await?;
        let outcome = self
            .inner
            .orchestrator
            .complete_with_release(
                batch_id,
                work_dir,
                &config,
                release_id,
                CancellationToken::new(),
            )
            .await?;
        self.apply_outcome(batch_id, &staged, work_dir, &outcome)
            .await
    }

    async fn resolve_config(&self) -> CoreResult<PipelineConfig> {
        let library_root = match self
            .inner
            .db
            .get_app_setting(SETTING_LIBRARY_ROOT)
            .await?
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
        {
            Some(path) => PathBuf::from(path),
            None => self
                .inner
                .db
                .list_library_roots()
                .await?
                .into_iter()
                .next()
                .map(|root| PathBuf::from(root.root_path))
                .ok_or_else(|| {
                    CoreError::PolicyViolation(
                        "no library root configured for download imports".to_string(),
                    )
                })?,
        };
        let path_template = self
            .inner
            .db
            .get_app_setting(SETTING_PATH_TEMPLATE)
            .await?
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_PATH_TEMPLATE.to_string());
        Ok(PipelineConfig {
            library_root,
            path_template,
            duplicate_policy: DuplicatePolicy::ReplaceLossyWithLossless,
            conversion_profile: None,
            lossy_to_lossless_policy: LossyToLosslessPolicy::Block,
        })
    }
}

/// Resolves the real file for a staged download, tolerating legacy rows that still point at
/// the `.soulcrate.part` path after the atomic rename to the final name.
fn resolve_staged_file(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let raw = path.as_os_str().to_string_lossy();
    if let Some(stripped) = raw.strip_suffix(".soulcrate.part") {
        let candidate = PathBuf::from(stripped);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

async fn move_into_batch(
    src: &Path,
    batch_dir: &Path,
    used_names: &mut HashSet<String>,
    fallback_stem: String,
) -> CoreResult<()> {
    let file_name = src.file_name().map_or_else(
        || format!("{fallback_stem}.bin"),
        |name| name.to_string_lossy().into_owned(),
    );
    let mut dest_name = file_name.clone();
    let mut counter = 1u32;
    while !used_names.insert(dest_name.clone()) {
        counter += 1;
        dest_name = format!("{counter}-{file_name}");
    }
    let dest = batch_dir.join(dest_name);
    if src == dest || dest.exists() {
        return Ok(());
    }
    if tokio::fs::rename(src, &dest).await.is_err() {
        tokio::fs::copy(src, &dest).await?;
        tokio::fs::remove_file(src).await?;
    }
    Ok(())
}

fn batch_root_for(staging_root: &Path, work_dir: &Path) -> Option<PathBuf> {
    let base = staging_root.join(BATCHES_DIR);
    let relative = work_dir.strip_prefix(&base).ok()?;
    let first = relative.components().next()?;
    Some(base.join(first.as_os_str()))
}
