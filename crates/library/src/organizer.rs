use crate::fs_ops::atomic_move;
use crate::mutations::{ensure_paths_under_writable_roots, ensure_write_mode_allows};
use crate::template::{render_track_path, sanitize_path_component};
use async_trait::async_trait;
use chrono::Utc;
use soulcrate_core::{
    Album, AlbumImportSpec, AppEvent, AudioFileMetadata, AudioFormat, CoreError, CoreResult,
    DuplicatePolicy, EventBus, FileOrganizer, ImportOutcome, LibraryRepository, MetadataStore,
    MovedFileReceipt, PathTemplateContext, TagKind, Track, normalize_key,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// Everything resolved during the read-only first pass of `import_album`
/// (metadata + rendered destination) so the write gates can be verified
/// before the first file is moved.
struct StagedImportTrack {
    src_path: PathBuf,
    dst_path: PathBuf,
    fmt: AudioFormat,
    disc: u32,
    track_num: u32,
    title: String,
    artist: String,
    meta: AudioFileMetadata,
}

/// Organizes staged albums into the music library, enforces duplicate policies,
/// and indexes them into `LibraryRepository`.
pub struct LibraryOrganizer {
    repo: Arc<dyn LibraryRepository>,
    metadata: Arc<dyn MetadataStore>,
    bus: EventBus,
}

impl LibraryOrganizer {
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

    fn collect_audio_files(dir: &Path) -> CoreResult<Vec<(PathBuf, AudioFormat, String)>> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file()
                && let Some(ext) = path.extension().and_then(|e| e.to_str())
                && let Some(fmt) = AudioFormat::from_extension(ext)
            {
                let ext_lower = ext.to_ascii_lowercase();
                files.push((path, fmt, ext_lower));
            }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(files)
    }

    async fn remove_album_files(&self, old_album_id: Uuid) -> CoreResult<()> {
        // Safety: never delete existing library files automatically. The old
        // album directory is moved aside into a sibling trash folder so the
        // user can recover it manually if needed.
        if let Some(old) = self.repo.get_album(old_album_id).await? {
            let root = Path::new(&old.album.root_path);
            if root.exists() {
                let root_str = old.album.root_path.trim_end_matches(['/', '\\']);
                let trash = PathBuf::from(format!("{root_str}.soulcrate-replaced-{old_album_id}"));
                if std::fs::rename(root, &trash).is_err() {
                    tracing::warn!(
                        "could not move replaced album {} aside; keeping files in place",
                        root.display()
                    );
                    return Err(CoreError::PolicyViolation(format!(
                        "no se pudo apartar el álbum reemplazado {}; no se eliminan archivos automáticamente",
                        root.display()
                    )));
                }
            }
        }
        self.repo.delete_album(old_album_id).await?;
        Ok(())
    }
}

#[async_trait]
impl FileOrganizer for LibraryOrganizer {
    fn render_track_path(&self, template: &str, ctx: &PathTemplateContext) -> CoreResult<PathBuf> {
        render_track_path(template, ctx)
    }

    async fn atomic_move(&self, src: &Path, dst: &Path) -> CoreResult<MovedFileReceipt> {
        atomic_move(src, dst).await
    }

    #[allow(clippy::too_many_lines)]
    async fn import_album(
        &self,
        staging_dir: &Path,
        spec: &AlbumImportSpec,
        policy: DuplicatePolicy,
    ) -> CoreResult<ImportOutcome> {
        // Sacred-library gate (a): the global write mode must allow writes
        // before the import inspects staging or touches anything.
        ensure_write_mode_allows(self.repo.as_ref()).await?;

        let audio_files = Self::collect_audio_files(staging_dir)?;
        if audio_files.is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "no supported audio files found in {}",
                staging_dir.display()
            )));
        }

        let dominant_format = audio_files[0].1;
        let norm_key = normalize_key(&spec.album_artist, &spec.album_title);
        let duplicates = self
            .repo
            .find_duplicates(&norm_key, spec.discogs_master_id)
            .await?;

        let mut replaced_old_id: Option<Uuid> = None;

        if let Some(existing) = duplicates.first() {
            match policy {
                DuplicatePolicy::Skip => {
                    return Ok(ImportOutcome::SkippedDuplicate {
                        existing_album_id: existing.id,
                    });
                }
                DuplicatePolicy::ReplaceLossyWithLossless => {
                    if !existing.is_lossless && dominant_format.is_lossless() {
                        replaced_old_id = Some(existing.id);
                    } else {
                        return Ok(ImportOutcome::SkippedDuplicate {
                            existing_album_id: existing.id,
                        });
                    }
                }
                DuplicatePolicy::KeepBoth => {}
            }
        }

        let now = Utc::now();
        let album_id = Uuid::new_v4();

        // Read-only first pass: resolve every destination path so the write
        // gates can be checked before the first move; a rejection must leave
        // no partial effects on disk or in the database.
        let mut staged: Vec<StagedImportTrack> = Vec::with_capacity(audio_files.len());
        for (idx, (src_path, fmt, ext)) in audio_files.into_iter().enumerate() {
            let meta = self.metadata.read_track_metadata(&src_path)?;
            let disc = meta.disc_number.unwrap_or(1);
            let track_num = meta
                .track_number
                .unwrap_or(u32::try_from(idx + 1).unwrap_or(1));
            let title = meta
                .title
                .clone()
                .unwrap_or_else(|| format!("Track {track_num:02}"));
            let artist = meta
                .artist
                .clone()
                .unwrap_or_else(|| spec.album_artist.clone());
            let genre = spec
                .genre
                .clone()
                .or_else(|| {
                    spec.tags
                        .iter()
                        .find(|t| t.kind == TagKind::Genre)
                        .map(|t| t.name.clone())
                })
                .or_else(|| meta.genre.clone())
                .unwrap_or_else(|| "Unknown".to_string());

            let ctx = PathTemplateContext {
                library_root: spec.library_root.clone(),
                genre,
                album_artist: spec.album_artist.clone(),
                artist: artist.clone(),
                year: spec.year,
                album: spec.album_title.clone(),
                format: fmt.as_str().to_string(),
                disc,
                track: track_num,
                title: title.clone(),
                ext,
            };

            let dst_path = self.render_track_path(&spec.path_template, &ctx)?;
            staged.push(StagedImportTrack {
                src_path,
                dst_path,
                fmt,
                disc,
                track_num,
                title,
                artist,
                meta,
            });
        }

        // Sacred-library gate (b): every rendered destination must fall under
        // a library root with `write_enabled = true` (same criterion as
        // `MutationManager::ensure_paths_writable`).
        let destinations: Vec<PathBuf> = staged.iter().map(|t| t.dst_path.clone()).collect();
        ensure_paths_under_writable_roots(self.repo.as_ref(), &destinations).await?;

        // Write pass: moves and track rows happen only after both gates pass.
        let mut tracks = Vec::with_capacity(staged.len());
        let mut total_duration_ms: i64 = 0;
        let mut max_disc: i32 = 1;
        let mut album_root: Option<PathBuf> = None;

        for item in staged {
            if album_root.is_none() {
                album_root = item.dst_path.parent().map(Path::to_path_buf);
            }

            let receipt = self.atomic_move(&item.src_path, &item.dst_path).await?;
            let fs_meta = tokio::fs::metadata(&item.dst_path).await?;
            let duration_ms = i64::try_from(item.meta.duration_ms).unwrap_or(0);
            total_duration_ms += duration_ms;

            let disc_i32 = i32::try_from(item.disc).unwrap_or(1);
            if disc_i32 > max_disc {
                max_disc = disc_i32;
            }

            tracks.push(Track {
                id: Uuid::new_v4(),
                album_id,
                disc_number: disc_i32,
                track_number: i32::try_from(item.track_num).unwrap_or(1),
                title: item.title,
                artist: item.artist,
                duration_ms,
                file_path: item.dst_path.to_string_lossy().into_owned(),
                file_size_bytes: i64::try_from(receipt.bytes_written).unwrap_or(0),
                file_mtime_unix: fs_meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0)),
                xxh3_hash: receipt.xxh3_hash,
                codec: item.fmt.codec_str().to_string(),
                is_lossless: item.fmt.is_lossless(),
                sample_rate_hz: i32::try_from(item.meta.sample_rate_hz).unwrap_or(44100),
                bit_depth: item.meta.bit_depth.map(i32::from),
                bitrate_kbps: item.meta.bitrate_kbps.and_then(|b| i32::try_from(b).ok()),
                channels: i32::from(item.meta.channels),
                has_cover_art: item.meta.has_cover_art,
                rg_track_gain_db: item.meta.replay_gain.track_gain_db,
                rg_track_peak: item.meta.replay_gain.track_peak,
                rg_album_gain_db: item.meta.replay_gain.album_gain_db,
                rg_album_peak: item.meta.replay_gain.album_peak,
                play_count: 0,
                last_played_at: None,
                integrity_verified_at: Some(now),
                missing_at: None,
                added_at: now,
                updated_at: now,
            });
        }

        let root_path = album_root.unwrap_or_else(|| {
            spec.library_root
                .join(sanitize_path_component(&spec.album_artist))
                .join(sanitize_path_component(&spec.album_title))
        });

        let album = Album {
            id: album_id,
            album_artist: spec.album_artist.clone(),
            title: spec.album_title.clone(),
            normalized_key: norm_key,
            year: spec.year,
            release_date: spec.release_date.clone(),
            format: dominant_format.as_str().to_string(),
            is_lossless: dominant_format.is_lossless(),
            total_discs: max_disc,
            total_tracks: i32::try_from(tracks.len()).unwrap_or(0),
            total_duration_ms,
            root_path: root_path.to_string_lossy().into_owned(),
            cover_path: None,
            cover_hash: None,
            discogs_release_id: spec.discogs_release_id,
            discogs_master_id: spec.discogs_master_id,
            label: spec.label.clone(),
            catalog_number: spec.catalog_number.clone(),
            match_score: spec.match_score,
            added_at: now,
            updated_at: now,
        };

        if let Some(old_id) = replaced_old_id {
            self.remove_album_files(old_id).await?;
            self.repo.upsert_album(&album, &tracks, &spec.tags).await?;
            self.bus.publish(AppEvent::AlbumReplaced {
                old_album_id: old_id,
                new_album_id: album_id,
                reason: "Upgraded lossy release to lossless".to_string(),
            });
            Ok(ImportOutcome::ReplacedLossy {
                old_album_id: old_id,
                new_album_id: album_id,
                track_count: tracks.len(),
            })
        } else {
            self.repo.upsert_album(&album, &tracks, &spec.tags).await?;
            self.bus.publish(AppEvent::AlbumAdded {
                album_id,
                title: album.title.clone(),
                artist: album.album_artist.clone(),
            });
            Ok(ImportOutcome::Imported {
                album_id,
                track_count: tracks.len(),
            })
        }
    }
}
