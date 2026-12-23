use soulcrate_core::{
    AlbumImportSpec, AudioConverter, AudioFormat, ConversionJob, CoreError, CoreResult,
    DiscogsRelease, FileOrganizer, MatchDecision, PipelineConfig, PipelineOutcome, Tag, TagKind,
};
use soulcrate_db::SqliteDb;
use soulcrate_tagger::AutoTagger;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Coordinates the full `SoulCrate` ingestion pipeline:
/// `/staging` -> `FLAC+CUE split` -> `Discogs + Scoring` -> `Auto-Tag / Review`
/// -> `Optional FFmpeg conversion` -> `Atomic Move + SQLite FTS5` -> `AlbumAdded`.
pub struct PipelineOrchestrator {
    _db: SqliteDb,
    converter: Arc<dyn AudioConverter>,
    tagger: Arc<AutoTagger>,
    organizer: Arc<dyn FileOrganizer>,
}

impl PipelineOrchestrator {
    #[must_use]
    pub fn new(
        db: SqliteDb,
        converter: Arc<dyn AudioConverter>,
        tagger: Arc<AutoTagger>,
        organizer: Arc<dyn FileOrganizer>,
    ) -> Self {
        Self {
            _db: db,
            converter,
            tagger,
            organizer,
        }
    }

    fn find_cue_and_flac(dir: &Path) -> CoreResult<Option<(PathBuf, PathBuf)>> {
        let mut cue_file: Option<PathBuf> = None;
        let mut flac_files: Vec<PathBuf> = Vec::new();

        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file()
                && let Some(ext) = path.extension().and_then(|e| e.to_str())
            {
                if ext.eq_ignore_ascii_case("cue") {
                    cue_file = Some(path);
                } else if ext.eq_ignore_ascii_case("flac") {
                    flac_files.push(path);
                }
            }
        }

        if let Some(cue) = cue_file
            && flac_files.len() == 1
        {
            return Ok(Some((flac_files.remove(0), cue)));
        }
        Ok(None)
    }

    fn collect_audio_files(dir: &Path) -> CoreResult<Vec<PathBuf>> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file()
                && let Some(ext) = path.extension().and_then(|e| e.to_str())
                && AudioFormat::from_extension(ext).is_some()
            {
                files.push(path);
            }
        }
        files.sort();
        Ok(files)
    }

    /// Splits a FLAC+CUE image into individual tracks (verifying integrity) when present.
    async fn prepare_work_dir(
        &self,
        staging_dir: &Path,
        cancel: &CancellationToken,
    ) -> CoreResult<PathBuf> {
        if let Some((flac_path, cue_path)) = Self::find_cue_and_flac(staging_dir)? {
            let split_dir = staging_dir.join("split");
            let split_tracks = self
                .converter
                .split_flac_cue(&flac_path, &cue_path, &split_dir, cancel.child_token())
                .await?;
            for track_path in &split_tracks {
                let integrity = self.converter.verify_flac_integrity(track_path).await?;
                if !integrity.is_valid {
                    return Err(CoreError::Integrity(format!(
                        "split FLAC failed integrity check: {}",
                        track_path.display()
                    )));
                }
            }
            Ok(split_dir)
        } else {
            Ok(staging_dir.to_path_buf())
        }
    }

    async fn finish_import(
        &self,
        work_dir: &Path,
        config: &PipelineConfig,
        rel: &DiscogsRelease,
        score: f32,
        cancel: &CancellationToken,
    ) -> CoreResult<PipelineOutcome> {
        let final_dir = if let Some(ref profile) = config.conversion_profile {
            let inputs = Self::collect_audio_files(work_dir)?;
            let conv_dir = work_dir.join("converted");
            let job = ConversionJob {
                job_id: Uuid::new_v4(),
                input_files: inputs,
                output_dir: conv_dir.clone(),
                profile: profile.clone(),
                lossy_to_lossless_policy: config.lossy_to_lossless_policy,
                max_concurrency: 4,
            };
            self.converter
                .convert_batch(job, cancel.child_token())
                .await?;
            conv_dir
        } else {
            work_dir.to_path_buf()
        };

        let mut tags = Vec::new();
        for g in &rel.genres {
            tags.push(Tag {
                name: g.clone(),
                kind: TagKind::Genre,
            });
        }
        for s in &rel.styles {
            tags.push(Tag {
                name: s.clone(),
                kind: TagKind::Style,
            });
        }

        let spec = AlbumImportSpec {
            library_root: config.library_root.clone(),
            path_template: config.path_template.clone(),
            album_artist: rel.artist.clone(),
            album_title: rel.title.clone(),
            genre: rel.styles.first().or_else(|| rel.genres.first()).cloned(),
            year: rel.year,
            release_date: rel.year.map(|y| y.to_string()),
            discogs_release_id: Some(i64::try_from(rel.release_id).unwrap_or(0)),
            discogs_master_id: rel.master_id.and_then(|m| i64::try_from(m).ok()),
            label: rel.label.clone(),
            catalog_number: rel.catalog_number.clone(),
            match_score: Some(score),
            tags,
        };

        let outcome = self
            .organizer
            .import_album(&final_dir, &spec, config.duplicate_policy)
            .await?;

        Ok(PipelineOutcome::Imported(outcome))
    }
    pub async fn process_batch(
        &self,
        batch_id: &str,
        staging_dir: &Path,
        config: &PipelineConfig,
        cancel: CancellationToken,
    ) -> CoreResult<PipelineOutcome> {
        let work_dir = self.prepare_work_dir(staging_dir, &cancel).await?;

        let decision = self
            .tagger
            .process_staging_album(batch_id, &work_dir)
            .await?;

        let scored = match decision {
            MatchDecision::AutoAccept(s) => *s,
            MatchDecision::NeedsManualReview { best_score, .. } => {
                return Ok(PipelineOutcome::NeedsReview {
                    batch_id: batch_id.to_string(),
                    best_score,
                });
            }
            MatchDecision::NoMatches => return Ok(PipelineOutcome::NoMatches),
        };

        self.finish_import(
            &work_dir,
            config,
            &scored.release,
            scored.breakdown.total,
            &cancel,
        )
        .await
    }

    /// Continues a staging album whose manual review selected `release_id`: applies the
    /// chosen release to the staging files, then converts (if configured) and imports.
    ///
    /// `work_dir` is the directory recorded in the review item (already split when the
    /// batch was FLAC+CUE).
    pub async fn complete_with_release(
        &self,
        batch_id: &str,
        work_dir: &Path,
        config: &PipelineConfig,
        release_id: u64,
        cancel: CancellationToken,
    ) -> CoreResult<PipelineOutcome> {
        let release = self
            .tagger
            .tag_staging_album_with_release(batch_id, work_dir, release_id)
            .await?;
        self.finish_import(work_dir, config, &release, 1.0, &cancel)
            .await
    }
}
