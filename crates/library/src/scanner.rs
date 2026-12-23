use crate::fs_ops::compute_xxh3_sampled;
use chrono::Utc;
use notify::RecursiveMode;
use notify_debouncer_full::{DebounceEventResult, new_debouncer};
use soulcrate_core::{
    Album, AppEvent, AudioFileMetadata, AudioFormat, CoreError, CoreResult, EventBus,
    LibraryRepository, MetadataStore, ScanRun, ScanRunStatus, Tag, TagKind, Track, normalize_key,
    normalize_library_root,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Concurrent tag probes. Scanning network mounts is latency-bound, so this is well above the
/// core count.
const DEFAULT_SCAN_CONCURRENCY: usize = 24;
/// Threads used to walk the directory tree in parallel (latency-bound on NFS/SMB).
const WALK_THREADS: usize = 16;
/// Emit a discovery event every this many audio files found while walking.
const DISCOVERY_EVENT_STEP: usize = 100;
const COVER_NAMES: &[&str] = &[
    "cover.jpg",
    "cover.jpeg",
    "cover.png",
    "folder.jpg",
    "folder.jpeg",
    "folder.png",
    "front.jpg",
    "front.jpeg",
    "front.png",
];

/// Outcome counters for one incremental scan pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanSummary {
    pub scanned_files: usize,
    pub unchanged_tracks: usize,
    pub indexed_tracks: usize,
    pub missing_tracks: usize,
}

struct DiscoveredFile {
    path: PathBuf,
    path_str: String,
    format: AudioFormat,
    size_bytes: i64,
    mtime_unix: i64,
}

struct AlbumGroup {
    album_dir: PathBuf,
    album_dir_str: String,
    cover_path: Option<String>,
    files: Vec<DiscoveredFile>,
}

/// Directory queue shared by the parallel walk workers.
struct WalkShared {
    queue: Mutex<Vec<PathBuf>>,
    wakeup: Condvar,
    /// Directories queued or currently being processed; the walk ends when it reaches zero.
    pending: AtomicUsize,
    found: AtomicUsize,
}

/// Per-worker results, merged once all workers finish.
#[derive(Default)]
struct WalkLocal {
    files: BTreeMap<PathBuf, Vec<DiscoveredFile>>,
    covers: HashMap<PathBuf, String>,
}

/// Fast, incremental directory scanner for indexing local music libraries (+50k tracks).
///
/// Unchanged files are reused from the database without opening or hashing them,
/// new/changed files are probed in parallel with bounded concurrency, renamed or
/// moved files are re-attached by their `xxh3` hash, and disappeared files are
/// marked as missing instead of being deleted.
pub struct LibraryScanner {
    repo: Arc<dyn LibraryRepository>,
    metadata: Arc<dyn MetadataStore>,
    bus: EventBus,
}

impl LibraryScanner {
    #[must_use]
    pub fn new(
        repo: Arc<dyn LibraryRepository>,
        metadata: Arc<dyn MetadataStore>,
        bus: EventBus,
    ) -> Self {
        Self {
            repo,
            metadata,
            bus,
        }
    }

    fn is_allowed_dir_name(name: &str) -> bool {
        !(name.starts_with('.') || name.eq_ignore_ascii_case("playlists"))
    }

    fn ensure_not_cancelled(cancel: Option<&CancellationToken>) -> CoreResult<()> {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(CoreError::Internal("library scan cancelled".to_string()));
        }
        Ok(())
    }

    /// Blocking parallel directory walk; groups audio files by album directory and captures
    /// size/mtime so change detection never touches disk again.
    ///
    /// Network mounts are latency-bound, so directories are processed by several threads
    /// pulling from a shared queue, and `on_found` is called periodically with the running
    /// number of audio files discovered.
    fn collect_album_groups(
        root: &Path,
        on_found: &(dyn Fn(usize) + Sync),
    ) -> (Vec<AlbumGroup>, usize) {
        let shared = WalkShared {
            queue: Mutex::new(vec![root.to_path_buf()]),
            wakeup: Condvar::new(),
            pending: AtomicUsize::new(1),
            found: AtomicUsize::new(0),
        };

        let locals: Vec<WalkLocal> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..WALK_THREADS)
                .map(|_| scope.spawn(|| Self::walk_worker(&shared, on_found)))
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok())
                .collect()
        });

        let mut grouped: BTreeMap<PathBuf, Vec<DiscoveredFile>> = BTreeMap::new();
        let mut covers: HashMap<PathBuf, String> = HashMap::new();
        for local in locals {
            for (dir, files) in local.files {
                grouped.entry(dir).or_default().extend(files);
            }
            covers.extend(local.covers);
        }

        let scanned_files = grouped.values().map(Vec::len).sum();
        on_found(scanned_files);

        let mut groups = Vec::with_capacity(grouped.len());
        for (album_dir, mut files) in grouped {
            files.sort_by(|a, b| a.path.cmp(&b.path));
            let cover_path = covers.remove(&album_dir);
            groups.push(AlbumGroup {
                album_dir_str: album_dir.to_string_lossy().into_owned(),
                album_dir,
                cover_path,
                files,
            });
        }
        (groups, scanned_files)
    }

    fn walk_worker(shared: &WalkShared, on_found: &(dyn Fn(usize) + Sync)) -> WalkLocal {
        let mut local = WalkLocal::default();
        loop {
            let next = {
                let mut queue = shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    if let Some(dir) = queue.pop() {
                        break Some(dir);
                    }
                    if shared.pending.load(Ordering::SeqCst) == 0 {
                        break None;
                    }
                    let (guard, _) = shared
                        .wakeup
                        .wait_timeout(queue, Duration::from_millis(50))
                        .unwrap_or_else(PoisonError::into_inner);
                    queue = guard;
                }
            };
            let Some(dir) = next else {
                shared.wakeup.notify_all();
                return local;
            };
            Self::walk_one_dir(&dir, shared, &mut local, on_found);
            if shared.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
                shared.wakeup.notify_all();
            }
        }
    }

    /// Lists one directory: queues sub-directories and records audio files and local covers
    /// using only the metadata `read_dir` already provides (no per-entry `stat` for non-audio).
    fn walk_one_dir(
        dir: &Path,
        shared: &WalkShared,
        local: &mut WalkLocal,
        on_found: &(dyn Fn(usize) + Sync),
    ) {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                tracing::warn!(path = %dir.display(), %error, "skipping unreadable directory");
                return;
            }
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();

            if file_type.is_dir() {
                if Self::is_allowed_dir_name(&name) {
                    shared.pending.fetch_add(1, Ordering::SeqCst);
                    shared
                        .queue
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(entry.path());
                    shared.wakeup.notify_one();
                }
                continue;
            }
            if !file_type.is_file() && !file_type.is_symlink() {
                continue;
            }

            let path = entry.path();
            if COVER_NAMES.iter().any(|c| c.eq_ignore_ascii_case(&name)) {
                local
                    .covers
                    .entry(dir.to_path_buf())
                    .or_insert_with(|| path.to_string_lossy().into_owned());
            }
            let Some(fmt) = path
                .extension()
                .and_then(|e| e.to_str())
                .and_then(AudioFormat::from_extension)
            else {
                continue;
            };
            let fs_meta = if file_type.is_symlink() {
                std::fs::metadata(&path)
                    .ok()
                    .filter(std::fs::Metadata::is_file)
            } else {
                entry.metadata().ok()
            };
            let Some(fs_meta) = fs_meta else {
                tracing::warn!(path = %path.display(), "skipping file with unreadable metadata");
                continue;
            };
            let size_bytes = i64::try_from(fs_meta.len()).unwrap_or(0);
            let mtime_unix = fs_meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));

            local
                .files
                .entry(dir.to_path_buf())
                .or_default()
                .push(DiscoveredFile {
                    path_str: path.to_string_lossy().into_owned(),
                    path,
                    format: fmt,
                    size_bytes,
                    mtime_unix,
                });
            let found = shared.found.fetch_add(1, Ordering::Relaxed) + 1;
            #[allow(clippy::manual_is_multiple_of)]
            if found % DISCOVERY_EVENT_STEP == 0 {
                on_found(found);
            }
        }
    }

    /// Incrementally scans `root` and returns the number of tracks present under it.
    pub async fn scan_directory(&self, root: &Path) -> CoreResult<usize> {
        self.scan_impl(root, false, None)
            .await
            .map(|summary| summary.indexed_tracks)
    }

    /// Same as [`Self::scan_directory`] but returns the full counters report.
    pub async fn scan_directory_with_report(&self, root: &Path) -> CoreResult<ScanSummary> {
        self.scan_impl(root, false, None).await
    }

    /// Re-probes every file even when size/mtime match. Used after the tag
    /// editor rewrites tags in place, which can preserve both size and second
    /// precision mtime.
    pub async fn scan_directory_force(&self, root: &Path) -> CoreResult<ScanSummary> {
        self.scan_impl(root, true, None).await
    }

    /// Incremental scan that cooperatively aborts when `cancel` is triggered.
    pub async fn scan_directory_cancellable(
        &self,
        root: &Path,
        cancel: &CancellationToken,
    ) -> CoreResult<ScanSummary> {
        self.scan_impl(root, false, Some(cancel)).await
    }

    async fn scan_impl(
        &self,
        root: &Path,
        force_refresh: bool,
        cancel: Option<&CancellationToken>,
    ) -> CoreResult<ScanSummary> {
        let started_at = Utc::now();
        let run_id = Uuid::new_v4();
        let root_for_query = normalize_library_root(root);

        if let Err(e) = self
            .repo
            .begin_scan_run(run_id, &root_for_query, started_at)
            .await
        {
            tracing::warn!(root = %root_for_query, error = %e, "failed to record scan run start");
        }

        let outcome = self
            .scan_inner(root, &root_for_query, force_refresh, cancel)
            .await;
        let finished_at = Utc::now();

        let (status, error_message) = match &outcome {
            Ok(_) => (ScanRunStatus::Completed, None),
            Err(e) => {
                let status = if cancel.is_some_and(CancellationToken::is_cancelled) {
                    ScanRunStatus::Cancelled
                } else {
                    ScanRunStatus::Failed
                };
                (status, Some(e.to_string()))
            }
        };
        let (scanned_files, unchanged_tracks, indexed_tracks, missing_tracks) = match &outcome {
            Ok(s) => (
                s.scanned_files,
                s.unchanged_tracks,
                s.indexed_tracks,
                s.missing_tracks,
            ),
            Err(_) => (0, 0, 0, 0),
        };

        let run = ScanRun {
            id: run_id,
            root_path: root_for_query.clone(),
            started_at,
            finished_at: Some(finished_at),
            status,
            scanned_files: i64::try_from(scanned_files).unwrap_or(0),
            unchanged_tracks: i64::try_from(unchanged_tracks).unwrap_or(0),
            indexed_tracks: i64::try_from(indexed_tracks).unwrap_or(0),
            missing_tracks: i64::try_from(missing_tracks).unwrap_or(0),
            error_message,
        };
        if let Err(e) = self.repo.finish_scan_run(&run).await {
            tracing::warn!(root = %root_for_query, error = %e, "failed to record scan run finish");
        }
        if outcome.is_ok()
            && let Err(e) = self
                .repo
                .touch_library_root(&root_for_query, finished_at)
                .await
        {
            tracing::warn!(root = %root_for_query, error = %e, "failed to touch library root");
        }

        outcome
    }

    /// Probes new/changed files (lofty metadata + xxh3 hash) with bounded concurrency.
    async fn probe_changed_files(
        &self,
        paths: Vec<PathBuf>,
        total_files: usize,
        unchanged_base: usize,
    ) -> HashMap<String, (AudioFileMetadata, String)> {
        let mut results = HashMap::with_capacity(paths.len());
        if paths.is_empty() {
            return results;
        }
        let semaphore = Arc::new(Semaphore::new(DEFAULT_SCAN_CONCURRENCY));
        let mut set: JoinSet<Option<(String, AudioFileMetadata, String)>> = JoinSet::new();

        let total_probe = paths.len();
        for path in paths {
            let semaphore = Arc::clone(&semaphore);
            let metadata = Arc::clone(&self.metadata);
            let path_str = path.to_string_lossy().into_owned();
            set.spawn(async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return None;
                };
                let meta_path = path.clone();
                let meta_result =
                    tokio::task::spawn_blocking(move || metadata.read_track_metadata(&meta_path))
                        .await;
                let meta = match meta_result {
                    Ok(Ok(meta)) => meta,
                    Ok(Err(e)) => {
                        tracing::warn!(path = %path_str, error = %e, "skipping unreadable audio file");
                        return None;
                    }
                    Err(e) => {
                        tracing::warn!(path = %path_str, error = %e, "metadata task failed");
                        return None;
                    }
                };
                match compute_xxh3_sampled(&path).await {
                    Ok(hash) => Some((path_str, meta, hash)),
                    Err(e) => {
                        tracing::warn!(path = %path_str, error = %e, "failed to hash audio file");
                        None
                    }
                }
            });
        }

        let mut probed = 0usize;
        while let Some(joined) = set.join_next().await {
            probed += 1;
            if let Ok(Some((path_str, meta, hash))) = joined {
                results.insert(path_str, (meta, hash));
            }
            if probed % 10 == 0 || probed == total_probe {
                self.bus.publish(AppEvent::LibraryScanProgress {
                    scanned_files: total_files,
                    indexed_tracks: (unchanged_base + probed).min(total_files),
                });
            }
        }
        results
    }

    #[allow(clippy::too_many_lines)]
    async fn scan_inner(
        &self,
        root: &Path,
        root_for_query: &str,
        force_refresh: bool,
        cancel: Option<&CancellationToken>,
    ) -> CoreResult<ScanSummary> {
        let walk_root = root.to_path_buf();
        let walk_bus = self.bus.clone();
        let (groups, scanned_files) = tokio::task::spawn_blocking(move || {
            Self::collect_album_groups(&walk_root, &|found_files| {
                walk_bus.publish(AppEvent::LibraryScanDiscovery { found_files });
            })
        })
        .await
        .map_err(|e| CoreError::Internal(format!("scan walk task failed: {e}")))?;

        let existing_tracks = self.repo.list_tracks_under_root(root_for_query).await?;
        let existing_albums = self.repo.list_albums_under_root(root_for_query).await?;
        let existing_tags = self.repo.list_album_tags_under_root(root_for_query).await?;

        let by_path: HashMap<String, Track> = existing_tracks
            .iter()
            .map(|t| (t.file_path.clone(), t.clone()))
            .collect();
        let mut by_hash: HashMap<String, Vec<Track>> =
            HashMap::with_capacity(existing_tracks.len());
        for track in &existing_tracks {
            by_hash
                .entry(track.xxh3_hash.clone())
                .or_default()
                .push(track.clone());
        }
        let album_by_root: HashMap<String, Album> = existing_albums
            .iter()
            .map(|a| (a.root_path.clone(), a.clone()))
            .collect();
        let all_discovered: HashSet<String> = groups
            .iter()
            .flat_map(|g| g.files.iter().map(|f| f.path_str.clone()))
            .collect();

        let mut to_probe: Vec<PathBuf> = Vec::new();
        if force_refresh {
            to_probe.extend(
                groups
                    .iter()
                    .flat_map(|g| g.files.iter().map(|f| f.path.clone())),
            );
        } else {
            for file in groups.iter().flat_map(|g| g.files.iter()) {
                let unchanged = by_path.get(&file.path_str).is_some_and(|t| {
                    t.file_size_bytes == file.size_bytes && t.file_mtime_unix == file.mtime_unix
                });
                if !unchanged {
                    to_probe.push(file.path.clone());
                }
            }
        }

        Self::ensure_not_cancelled(cancel)?;
        let unchanged_base = scanned_files.saturating_sub(to_probe.len());
        self.bus.publish(AppEvent::LibraryScanProgress {
            scanned_files,
            indexed_tracks: 0,
        });
        let probes = self
            .probe_changed_files(to_probe, scanned_files, unchanged_base)
            .await;
        Self::ensure_not_cancelled(cancel)?;

        let now = Utc::now();
        let mut indexed_tracks = 0usize;
        let mut unchanged_tracks = 0usize;
        let mut claimed_ids: HashSet<Uuid> = HashSet::with_capacity(existing_tracks.len());

        for group in &groups {
            Self::ensure_not_cancelled(cancel)?;
            let existing_album = album_by_root.get(&group.album_dir_str);
            let album_id = existing_album.map_or_else(Uuid::new_v4, |a| a.id);
            let album_added_at = existing_album.map_or(now, |a| a.added_at);
            let dominant_fmt = group.files.first().map_or(AudioFormat::Flac, |f| f.format);

            let mut fresh_artist: Option<String> = None;
            let mut fresh_title: Option<String> = None;
            let mut fresh_year: Option<i32> = None;
            let mut fresh_genre: Option<String> = None;
            let mut fresh_style: Option<String> = None;
            let mut fresh_label: Option<String> = None;
            let mut fresh_catalog: Option<String> = None;
            let mut fresh_release_id: Option<i64> = None;

            let mut tracks: Vec<Track> = Vec::with_capacity(group.files.len());
            let mut total_duration_ms: i64 = 0;

            for (idx, file) in group.files.iter().enumerate() {
                Self::ensure_not_cancelled(cancel)?;
                let existing_by_path = by_path.get(&file.path_str);
                let is_unchanged = existing_by_path.is_some_and(|t| {
                    t.file_size_bytes == file.size_bytes && t.file_mtime_unix == file.mtime_unix
                });
                if is_unchanged && !force_refresh {
                    if let Some(prev) = existing_by_path {
                        let mut track = prev.clone();
                        track.album_id = album_id;
                        track.missing_at = None;
                        unchanged_tracks += 1;
                        claimed_ids.insert(track.id);
                        total_duration_ms += track.duration_ms;
                        tracks.push(track);
                        continue;
                    }
                }

                let Some((meta, hash)) = probes.get(&file.path_str) else {
                    continue;
                };

                if fresh_artist.is_none() {
                    fresh_artist = meta.album_artist.clone().or_else(|| meta.artist.clone());
                }
                if fresh_title.is_none() {
                    fresh_title.clone_from(&meta.album);
                }
                if fresh_year.is_none() {
                    fresh_year = meta.year;
                }
                if fresh_genre.is_none() {
                    fresh_genre.clone_from(&meta.genre);
                }
                if fresh_style.is_none() {
                    fresh_style.clone_from(&meta.style);
                }
                if fresh_label.is_none() {
                    fresh_label.clone_from(&meta.label);
                }
                if fresh_catalog.is_none() {
                    fresh_catalog.clone_from(&meta.catalog_number);
                }
                if fresh_release_id.is_none() {
                    fresh_release_id = meta.discogs_release_id;
                }

                let moved_candidate = if existing_by_path.is_some() {
                    None
                } else {
                    by_hash.get(hash).and_then(|candidates| {
                        candidates.iter().find(|cand| {
                            !claimed_ids.contains(&cand.id)
                                && !all_discovered.contains(&cand.file_path)
                        })
                    })
                };
                let reused = existing_by_path.or(moved_candidate);
                let (track_id, added_at, play_count, last_played_at) = reused.map_or_else(
                    || (Uuid::new_v4(), now, 0, None),
                    |prev| (prev.id, prev.added_at, prev.play_count, prev.last_played_at),
                );
                let fallback_artist = fresh_artist
                    .clone()
                    .or_else(|| existing_album.map(|a| a.album_artist.clone()))
                    .unwrap_or_else(|| "Unknown Artist".to_string());
                let track_number = i32::try_from(
                    meta.track_number
                        .unwrap_or(u32::try_from(idx + 1).unwrap_or(1)),
                )
                .unwrap_or(1);
                let disc_number = i32::try_from(meta.disc_number.unwrap_or(1)).unwrap_or(1);
                let duration_ms = i64::try_from(meta.duration_ms).unwrap_or(0);

                let track = Track {
                    id: track_id,
                    album_id,
                    disc_number,
                    track_number,
                    title: meta
                        .title
                        .clone()
                        .unwrap_or_else(|| format!("Track {:02}", idx + 1)),
                    artist: meta.artist.clone().unwrap_or(fallback_artist),
                    duration_ms,
                    file_path: file.path_str.clone(),
                    file_size_bytes: file.size_bytes,
                    file_mtime_unix: file.mtime_unix,
                    xxh3_hash: hash.clone(),
                    codec: file.format.codec_str().to_string(),
                    is_lossless: file.format.is_lossless(),
                    sample_rate_hz: i32::try_from(meta.sample_rate_hz).unwrap_or(44_100),
                    bit_depth: meta.bit_depth.map(i32::from),
                    bitrate_kbps: meta.bitrate_kbps.and_then(|b| i32::try_from(b).ok()),
                    channels: i32::from(meta.channels),
                    has_cover_art: meta.has_cover_art,
                    rg_track_gain_db: meta.replay_gain.track_gain_db,
                    rg_track_peak: meta.replay_gain.track_peak,
                    rg_album_gain_db: meta.replay_gain.album_gain_db,
                    rg_album_peak: meta.replay_gain.album_peak,
                    play_count,
                    last_played_at,
                    integrity_verified_at: Some(now),
                    missing_at: None,
                    added_at,
                    updated_at: now,
                };
                claimed_ids.insert(track.id);
                total_duration_ms += track.duration_ms;
                tracks.push(track);
            }

            if tracks.is_empty() {
                continue;
            }

            let existing_tag_list = existing_album
                .and_then(|a| existing_tags.get(&a.id))
                .cloned()
                .unwrap_or_default();
            let album_genre = fresh_genre.or_else(|| {
                existing_tag_list
                    .iter()
                    .find(|t| t.kind == TagKind::Genre)
                    .map(|t| t.name.clone())
            });
            let album_style = fresh_style.or_else(|| {
                existing_tag_list
                    .iter()
                    .find(|t| t.kind == TagKind::Style)
                    .map(|t| t.name.clone())
            });

            let mut tags = Vec::new();
            if let Some(ref g) = album_genre {
                tags.push(Tag {
                    name: g.clone(),
                    kind: TagKind::Genre,
                });
            }
            if let Some(ref s) = album_style
                && !tags.iter().any(|t| t.name.eq_ignore_ascii_case(s))
            {
                tags.push(Tag {
                    name: s.clone(),
                    kind: TagKind::Style,
                });
            }

            let resolved_artist = fresh_artist
                .or_else(|| existing_album.map(|a| a.album_artist.clone()))
                .unwrap_or_else(|| "Unknown Artist".to_string());
            let resolved_title = fresh_title
                .or_else(|| existing_album.map(|a| a.title.clone()))
                .unwrap_or_else(|| {
                    group
                        .album_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Unknown Album")
                        .to_string()
                });
            let album_year = fresh_year.or_else(|| existing_album.and_then(|a| a.year));
            let album_label = fresh_label.or_else(|| existing_album.and_then(|a| a.label.clone()));
            let album_catalog =
                fresh_catalog.or_else(|| existing_album.and_then(|a| a.catalog_number.clone()));
            let album_release_id =
                fresh_release_id.or_else(|| existing_album.and_then(|a| a.discogs_release_id));
            let cover_path = group
                .cover_path
                .clone()
                .or_else(|| existing_album.and_then(|a| a.cover_path.clone()));
            let max_disc = tracks.iter().map(|t| t.disc_number).max().unwrap_or(1);

            let album = Album {
                id: album_id,
                album_artist: resolved_artist.clone(),
                title: resolved_title.clone(),
                normalized_key: normalize_key(&resolved_artist, &resolved_title),
                year: album_year,
                release_date: existing_album.and_then(|a| a.release_date.clone()),
                format: dominant_fmt.as_str().to_string(),
                is_lossless: dominant_fmt.is_lossless(),
                total_discs: max_disc,
                total_tracks: i32::try_from(tracks.len()).unwrap_or(0),
                total_duration_ms,
                root_path: group.album_dir_str.clone(),
                cover_path,
                cover_hash: existing_album.and_then(|a| a.cover_hash.clone()),
                discogs_release_id: album_release_id,
                discogs_master_id: existing_album.and_then(|a| a.discogs_master_id),
                label: album_label,
                catalog_number: album_catalog,
                match_score: existing_album.and_then(|a| a.match_score),
                added_at: album_added_at,
                updated_at: now,
            };

            let track_count = tracks.len();
            self.repo.upsert_album(&album, &tracks, &tags).await?;
            indexed_tracks += track_count;
            if existing_album.is_none() {
                self.bus.publish(AppEvent::AlbumAdded {
                    album_id,
                    title: album.title.clone(),
                    artist: album.album_artist.clone(),
                });
            }
            self.bus.publish(AppEvent::LibraryScanProgress {
                scanned_files,
                indexed_tracks,
            });
        }

        let missing_ids: Vec<Uuid> = existing_tracks
            .iter()
            .filter(|t| t.missing_at.is_none())
            .filter(|t| !claimed_ids.contains(&t.id))
            .filter(|t| !all_discovered.contains(&t.file_path))
            .map(|t| t.id)
            .collect();
        let missing_tracks = if missing_ids.is_empty() {
            0
        } else {
            self.repo.mark_tracks_missing(&missing_ids).await?
        };

        if missing_tracks > 0 {
            let missing_set: HashSet<Uuid> = missing_ids.iter().copied().collect();
            let mut album_had_new_missing: HashSet<Uuid> = HashSet::new();
            let mut album_all_missing: HashMap<Uuid, bool> = HashMap::new();
            for track in &existing_tracks {
                let entry = album_all_missing.entry(track.album_id).or_insert(true);
                let is_missing_now = missing_set.contains(&track.id) || track.missing_at.is_some();
                if !is_missing_now {
                    *entry = false;
                }
                if missing_set.contains(&track.id) {
                    album_had_new_missing.insert(track.album_id);
                }
            }
            for album_id in album_had_new_missing {
                if album_all_missing.get(&album_id).copied().unwrap_or(false) {
                    self.bus.publish(AppEvent::AlbumRemoved { album_id });
                }
            }
        }

        self.repo
            .delete_empty_albums_under_root(root_for_query)
            .await?;

        Ok(ScanSummary {
            scanned_files,
            unchanged_tracks,
            indexed_tracks,
            missing_tracks,
        })
    }
}

/// Real-time filesystem watcher using `notify-debouncer-full` and `CancellationToken`.
///
/// Events are batched per debounce window into the set of affected directories,
/// and only those directories are rescanned (deletions included: a directory that
/// no longer exists still marks its former tracks as missing).
pub struct LibraryWatcher;

impl LibraryWatcher {
    pub fn watch(
        root: &Path,
        scanner: Arc<LibraryScanner>,
        cancel: CancellationToken,
    ) -> CoreResult<tokio::task::JoinHandle<()>> {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<BTreeSet<PathBuf>>(64);
        let watched_root = root.to_path_buf();
        let filter_root = root.to_path_buf();

        let mut debouncer = new_debouncer(
            Duration::from_millis(800),
            None,
            move |result: DebounceEventResult| {
                if let Ok(events) = result {
                    let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
                    for ev in events {
                        for path in &ev.paths {
                            if let Some(parent) = path.parent()
                                && parent.starts_with(&filter_root)
                            {
                                dirs.insert(parent.to_path_buf());
                            } else if path.starts_with(&filter_root) {
                                dirs.insert(filter_root.clone());
                            }
                        }
                    }
                    if !dirs.is_empty() {
                        let _ = tx.try_send(dirs);
                    }
                }
            },
        )
        .map_err(|e| CoreError::Internal(format!("notify debouncer init failed: {e}")))?;

        debouncer
            .watch(&watched_root, RecursiveMode::Recursive)
            .map_err(|e| CoreError::Internal(format!("notify watch failed: {e}")))?;

        let handle = tokio::spawn(async move {
            let _keep_debouncer_alive = debouncer;
            loop {
                tokio::select! {
                    () = cancel.cancelled() => {
                        tracing::info!("library watcher cancelled cleanly");
                        break;
                    }
                    Some(dirs) = rx.recv() => {
                        for dir in dirs {
                            if let Err(e) = scanner.scan_directory_cancellable(&dir, &cancel).await {
                                if cancel.is_cancelled() {
                                    break;
                                }
                                tracing::warn!(dir = %dir.display(), error = %e, "watcher rescan failed");
                            }
                        }
                    }
                }
            }
        });

        Ok(handle)
    }
}
