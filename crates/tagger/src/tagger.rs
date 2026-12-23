use chrono::Utc;
use soulcrate_core::{
    AlbumWithTracks, AppEvent, AudioFormat, AutoTagApplyReport, AutoTagAssignment,
    AutoTagCandidateSummary, AutoTagPreviewItem, AutoTagPreviewResponse, CoreError, CoreResult,
    DiscogsClient, DiscogsRelease, DiscogsSearchQuery, EditableTags, EventBus, LibraryRepository,
    LocalAlbumFingerprint, LocalTrackFingerprint, MatchDecision, MetadataStore, MutationOperations,
    MutationPlanCreated, PlannedEdit, ReleaseMatcher, ReviewQueueItem, ScoredCandidate,
};
use soulcrate_db::SqliteDb;
use soulcrate_library::{LibraryScanner, TagEditorService};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// Orchestrates Discogs lookup, deterministic scoring, auto-tagging (`lofty`),
/// cover art embedding, and manual review queue fallback (`score < 0.85`).
pub struct AutoTagger {
    client: Arc<dyn DiscogsClient>,
    matcher: Arc<dyn ReleaseMatcher>,
    metadata: Arc<dyn MetadataStore>,
    db: SqliteDb,
    bus: EventBus,
}

impl AutoTagger {
    #[must_use]
    pub fn new(
        client: Arc<dyn DiscogsClient>,
        matcher: Arc<dyn ReleaseMatcher>,
        metadata: Arc<dyn MetadataStore>,
        db: SqliteDb,
        bus: EventBus,
    ) -> Self {
        Self {
            client,
            matcher,
            metadata,
            db,
            bus,
        }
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

    async fn apply_release_tags(
        &self,
        batch_id: &str,
        files: &[PathBuf],
        rel: &DiscogsRelease,
        score: f32,
    ) -> CoreResult<()> {
        let cover = if let Some(ref url) = rel.cover_url {
            self.client.download_cover(url).await.ok()
        } else {
            None
        };

        let total_tracks = u32::try_from(files.len()).ok();
        let positions: Vec<(u32, u32)> = files
            .iter()
            .enumerate()
            .map(|(idx, _)| {
                let fallback = u32::try_from(idx + 1).unwrap_or(1);
                rel.tracklist.get(idx).map_or((1, fallback), |t| {
                    Self::parse_discogs_position(&t.position, fallback)
                })
            })
            .collect();
        let total_discs = positions.iter().map(|(d, _)| *d).max().unwrap_or(1);
        let primary_genre = rel.styles.first().or_else(|| rel.genres.first()).cloned();
        let style = rel.styles.first().cloned();
        let release_id_i64 = i64::try_from(rel.release_id).ok();

        for (idx, path) in files.iter().enumerate() {
            let discogs_track = rel.tracklist.get(idx);
            let track_title = discogs_track.map(|t| t.title.clone());
            let track_artist = discogs_track
                .and_then(|t| t.artist.clone())
                .unwrap_or_else(|| rel.artist.clone());
            let (disc_number, track_number) = positions[idx];

            let tags = EditableTags {
                title: track_title,
                artist: Some(track_artist),
                album_artist: Some(rel.artist.clone()),
                album: Some(rel.title.clone()),
                year: rel.year,
                track_number: Some(track_number),
                total_tracks,
                disc_number: Some(disc_number),
                total_discs: Some(total_discs),
                genre: primary_genre.clone(),
                style: style.clone(),
                label: rel.label.clone(),
                catalog_number: rel.catalog_number.clone(),
                country: rel.country.clone(),
                discogs_release_id: release_id_i64,
                discogs_format: rel.format.clone(),
                replay_gain: None,
            };
            self.metadata.write_track_metadata(path, &tags)?;
            if let Some((ref bytes, ref mime)) = cover {
                self.metadata.embed_cover_art(path, bytes, mime)?;
            }
        }

        self.bus.publish(AppEvent::AlbumMatched {
            batch_id: batch_id.to_string(),
            discogs_release_id: rel.release_id,
            score,
        });
        Ok(())
    }

    /// Applies a manually selected Discogs release to a staging album: fetches the release,
    /// writes tags/cover on the staging audio files and publishes `AlbumMatched`.
    pub async fn tag_staging_album_with_release(
        &self,
        batch_id: &str,
        staging_dir: &Path,
        release_id: u64,
    ) -> CoreResult<DiscogsRelease> {
        let files = Self::collect_audio_files(staging_dir)?;
        if files.is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "no audio files found in {}",
                staging_dir.display()
            )));
        }
        let rel = self.client.get_release(release_id).await?;
        self.apply_release_tags(batch_id, &files, &rel, 1.0).await?;
        Ok(rel)
    }

    fn parse_discogs_position(position: &str, fallback_track: u32) -> (u32, u32) {
        let trimmed = position.trim();
        if trimmed.is_empty() {
            return (1, fallback_track);
        }

        if let Some((disc_part, track_part)) =
            trimmed.split_once('-').or_else(|| trimmed.split_once('.'))
        {
            let disc_digits: String = disc_part.chars().filter(char::is_ascii_digit).collect();
            let track_digits: String = track_part.chars().filter(char::is_ascii_digit).collect();
            if let (Ok(d), Ok(t)) = (disc_digits.parse::<u32>(), track_digits.parse::<u32>())
                && d > 0
                && t > 0
            {
                return (d, t);
            }
        }

        let mut chars = trimmed.chars();
        if let Some(first) = chars.next()
            && first.is_ascii_alphabetic()
        {
            let rest_digits: String = chars.filter(char::is_ascii_digit).collect();
            if !rest_digits.is_empty() {
                let side_idx = u32::from(first.to_ascii_uppercase() as u8 - b'A');
                let disc = (side_idx / 2) + 1;
                return (disc, fallback_track);
            }
        }

        if let Ok(num) = trimmed.parse::<u32>()
            && num > 0
        {
            return (1, num);
        }

        (1, fallback_track)
    }

    #[allow(clippy::too_many_lines)]
    pub async fn process_staging_album(
        &self,
        batch_id: &str,
        staging_dir: &Path,
    ) -> CoreResult<MatchDecision> {
        let files = Self::collect_audio_files(staging_dir)?;
        if files.is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "no audio files found in {}",
                staging_dir.display()
            )));
        }

        let mut artist = String::new();
        let mut album = String::new();
        let mut year: Option<i32> = None;
        let mut track_fps = Vec::with_capacity(files.len());

        for (idx, path) in files.iter().enumerate() {
            let meta = self.metadata.read_track_metadata(path)?;
            if idx == 0 {
                artist = meta
                    .album_artist
                    .or(meta.artist)
                    .unwrap_or_else(|| "Unknown Artist".to_string());
                album = meta.album.unwrap_or_else(|| "Unknown Album".to_string());
                year = meta.year;
            }
            track_fps.push(LocalTrackFingerprint {
                title: meta
                    .title
                    .unwrap_or_else(|| format!("Track {:02}", idx + 1)),
                duration_ms: meta.duration_ms,
            });
        }

        let fingerprint = LocalAlbumFingerprint {
            artist: artist.clone(),
            album: album.clone(),
            tracks: track_fps,
        };

        let search_results = self
            .client
            .search_releases(&DiscogsSearchQuery {
                artist: artist.clone(),
                album: album.clone(),
                year,
            })
            .await?;

        let mut releases = Vec::new();
        for hit in search_results.into_iter().take(8) {
            if let Ok(rel) = self.client.get_release(hit.release_id).await {
                releases.push(rel);
            }
        }

        let decision = self.matcher.rank_candidates(&fingerprint, &releases);

        match &decision {
            MatchDecision::AutoAccept(scored) => {
                self.apply_release_tags(batch_id, &files, &scored.release, scored.breakdown.total)
                    .await?;
            }
            MatchDecision::NeedsManualReview {
                best_score,
                top_candidates,
            } => {
                let review_id = Uuid::new_v4();
                let candidates_json = serde_json::to_string(top_candidates)
                    .map_err(|e| CoreError::Internal(e.to_string()))?;

                let item = ReviewQueueItem {
                    id: review_id,
                    batch_id: batch_id.to_string(),
                    staging_dir: staging_dir.to_string_lossy().into_owned(),
                    detected_artist: Some(artist),
                    detected_album: Some(album),
                    track_count: i32::try_from(files.len()).unwrap_or(0),
                    best_score: *best_score,
                    candidates_json,
                    status: "pending".to_string(),
                    selected_release_id: None,
                    created_at: Utc::now(),
                    resolved_at: None,
                };
                self.db.enqueue_review(&item).await?;

                self.bus.publish(AppEvent::ReviewRequired {
                    review_id,
                    batch_id: batch_id.to_string(),
                    best_score: *best_score,
                    candidate_count: top_candidates.len(),
                });
            }
            MatchDecision::NoMatches => {}
        }

        Ok(decision)
    }

    fn album_fingerprint(album: &AlbumWithTracks) -> LocalAlbumFingerprint {
        LocalAlbumFingerprint {
            artist: album.album.album_artist.clone(),
            album: album.album.title.clone(),
            tracks: album
                .tracks
                .iter()
                .filter(|t| t.missing_at.is_none())
                .map(|t| LocalTrackFingerprint {
                    title: t.title.clone(),
                    duration_ms: u64::try_from(t.duration_ms).unwrap_or(0),
                })
                .collect(),
        }
    }

    /// Searches Discogs for already-indexed albums and returns scored candidates
    /// without writing any tags (dry-run for bulk auto-tagging).
    #[allow(clippy::too_many_lines)]
    pub async fn preview_library(
        &self,
        album_ids: Option<&[Uuid]>,
        limit: u32,
    ) -> CoreResult<AutoTagPreviewResponse> {
        let ids: Vec<Uuid> = if let Some(ids) = album_ids {
            ids.iter().copied().take(50).collect()
        } else {
            self.db
                .list_autotag_candidate_ids(limit.clamp(1, 50))
                .await?
        };

        let mut items = Vec::with_capacity(ids.len());
        for album_id in ids {
            let Some(album) = self.db.get_album(album_id).await? else {
                continue;
            };
            let fingerprint = Self::album_fingerprint(&album);
            let search_results = self
                .client
                .search_releases(&DiscogsSearchQuery {
                    artist: album.album.album_artist.clone(),
                    album: album.album.title.clone(),
                    year: album.album.year,
                })
                .await
                .unwrap_or_default();

            let mut releases = Vec::new();
            for hit in search_results.into_iter().take(5) {
                if let Ok(rel) = self.client.get_release(hit.release_id).await {
                    releases.push(rel);
                }
            }

            let decision = self.matcher.rank_candidates(&fingerprint, &releases);
            let (status, best_score, scored_list): (String, Option<f32>, Vec<ScoredCandidate>) =
                match decision {
                    MatchDecision::AutoAccept(scored) => {
                        let best = *scored;
                        let score = best.breakdown.total;
                        ("auto_accept".to_string(), Some(score), vec![best])
                    }
                    MatchDecision::NeedsManualReview {
                        best_score,
                        top_candidates,
                    } => (
                        "needs_review".to_string(),
                        Some(best_score),
                        top_candidates.into_iter().take(3).collect(),
                    ),
                    MatchDecision::NoMatches => ("no_match".to_string(), None, Vec::new()),
                };

            let candidates = scored_list
                .iter()
                .map(|scored| AutoTagCandidateSummary {
                    release_id: scored.release.release_id,
                    title: scored.release.title.clone(),
                    artist: scored.release.artist.clone(),
                    year: scored.release.year,
                    score: scored.breakdown.total,
                    cover_url: scored.release.cover_url.clone(),
                })
                .collect();

            items.push(AutoTagPreviewItem {
                album_id,
                album_artist: album.album.album_artist.clone(),
                album_title: album.album.title.clone(),
                year: album.album.year,
                best_score,
                status,
                candidates,
            });
        }

        Ok(AutoTagPreviewResponse { items })
    }

    /// Resolves confirmed Discogs assignments into an immutable mutation plan
    /// (no library files are touched until the plan is explicitly applied).
    #[allow(clippy::too_many_lines)]
    pub async fn plan_library(
        &self,
        assignments: &[AutoTagAssignment],
        embed_cover: bool,
        use_style_as_genre: bool,
        editor: &TagEditorService,
    ) -> CoreResult<MutationPlanCreated> {
        let mut edits = Vec::new();
        let mut album_ids: Vec<Uuid> = Vec::new();
        let mut skipped_files = 0usize;
        let mut warnings: Vec<String> = Vec::new();

        for assignment in assignments {
            let Some(album) = self.db.get_album(assignment.album_id).await? else {
                warnings.push(format!("album {} not found", assignment.album_id));
                continue;
            };
            let file_paths: Vec<PathBuf> = album
                .tracks
                .iter()
                .filter(|t| t.missing_at.is_none())
                .map(|t| PathBuf::from(&t.file_path))
                .collect();
            if file_paths.is_empty() {
                warnings.push(format!(
                    "album {} has no present tracks",
                    assignment.album_id
                ));
                continue;
            }
            let rel = match self.client.get_release(assignment.release_id).await {
                Ok(rel) => rel,
                Err(e) => {
                    warnings.push(format!(
                        "album {}: release {}: {e}",
                        assignment.album_id, assignment.release_id
                    ));
                    skipped_files += file_paths.len();
                    continue;
                }
            };
            let staged_cover = if embed_cover {
                if let Some(url) = rel.cover_url.as_deref() {
                    match self.client.download_cover(url).await {
                        Ok((bytes, mime)) => {
                            let ext = mime.rsplit('/').next().unwrap_or("jpg");
                            let staged = editor.mutations().stage_bytes(&bytes, ext)?;
                            Some((staged.to_string_lossy().into_owned(), mime))
                        }
                        Err(e) => {
                            warnings.push(format!(
                                "album {}: cover download failed: {e}",
                                assignment.album_id
                            ));
                            None
                        }
                    }
                } else {
                    None
                }
            } else {
                None
            };

            let patches = build_release_patches(&rel, &file_paths, use_style_as_genre);
            for (path, fields) in patches {
                if !path.is_file() {
                    skipped_files += 1;
                    continue;
                }
                edits.push(PlannedEdit {
                    path: path.to_string_lossy().into_owned(),
                    set_fields: fields,
                    remove_fields: Vec::new(),
                    cover_file: staged_cover.as_ref().map(|(p, _)| p.clone()),
                    cover_mime: staged_cover.as_ref().map(|(_, m)| m.clone()),
                    remove_cover: false,
                });
            }
            album_ids.push(assignment.album_id);
        }

        let context_json = serde_json::to_string(&serde_json::json!({
            "album_ids": album_ids,
            "warnings": warnings,
        }))
        .map_err(|e| CoreError::Internal(format!("serialize autotag context: {e}")))?;
        let description = format!(
            "Auto-etiquetar {} álbum(es), {} archivo(s)",
            album_ids.len(),
            edits.len()
        );
        editor
            .create_edits_plan(
                "autotag_apply",
                &description,
                edits,
                skipped_files,
                context_json,
            )
            .await
    }

    /// Applies a previously planned bulk auto-tagging mutation.
    pub async fn apply_library_plan(
        &self,
        plan_id: Uuid,
        editor: &TagEditorService,
        scanner: &LibraryScanner,
    ) -> CoreResult<AutoTagApplyReport> {
        let (plan, _) = editor.mutations().get_plan(plan_id).await?;
        if plan.kind != "autotag_apply" {
            return Err(CoreError::InvalidInput(
                "mutation plan is not an autotag plan".to_string(),
            ));
        }
        let ops: MutationOperations = serde_json::from_str(&plan.payload_json)
            .map_err(|e| CoreError::Internal(format!("invalid autotag payload: {e}")))?;
        let mut warnings: Vec<String> = Vec::new();
        let mut album_count = 0usize;
        if let Ok(context) = serde_json::from_str::<serde_json::Value>(&ops.context_json) {
            if let Some(ids) = context
                .get("album_ids")
                .and_then(serde_json::Value::as_array)
            {
                album_count = ids.len();
            }
            if let Some(list) = context
                .get("warnings")
                .and_then(serde_json::Value::as_array)
            {
                warnings = list
                    .iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect();
            }
        }
        let outcome = editor
            .mutations()
            .apply_plan(plan_id, Some(scanner))
            .await?;
        let mut errors = outcome.errors;
        errors.extend(warnings);
        Ok(AutoTagApplyReport {
            applied_albums: if outcome.applied_edits > 0 {
                album_count
            } else {
                0
            },
            applied_files: outcome.applied_edits,
            reindexed_dirs: outcome.reindexed_dirs,
            errors,
        })
    }
}

/// Builds per-file tag patch maps from a `DiscogsRelease`, matching Mp3tag's `Discogs.src`
/// field mapping (`TITLE`, `ARTIST`, `ALBUMARTIST`, `ALBUM`, `DATE`, `TRACKNUMBER`, `TRACKTOTAL`,
/// `DISCNUMBER`, `DISCTOTAL`, `GENRE`, `Style`, `LABEL`, `CATALOGNUMBER`, `COUNTRY`,
/// `DISCOGS_RELEASE_ID`, `DISCOGS_FORMAT`, `BARCODE`, `COMPOSER`, `MIXARTIST`).
#[must_use]
pub fn build_release_patches(
    rel: &DiscogsRelease,
    file_paths: &[PathBuf],
    use_style_as_genre: bool,
) -> Vec<(PathBuf, BTreeMap<String, String>)> {
    let positions: Vec<(u32, u32)> = file_paths
        .iter()
        .enumerate()
        .map(|(idx, _)| {
            let fallback = u32::try_from(idx + 1).unwrap_or(1);
            rel.tracklist.get(idx).map_or((1, fallback), |t| {
                AutoTagger::parse_discogs_position(&t.position, fallback)
            })
        })
        .collect();

    let total_discs = positions.iter().map(|(d, _)| *d).max().unwrap_or(1);
    let total_tracks = file_paths.len();
    let genre_val = if use_style_as_genre {
        rel.styles.first().or_else(|| rel.genres.first())
    } else {
        rel.genres.first().or_else(|| rel.styles.first())
    };
    let style_val = rel.styles.first();

    let mut out = Vec::with_capacity(file_paths.len());
    for (idx, path) in file_paths.iter().enumerate() {
        let mut fields = BTreeMap::new();
        let (disc_number, track_number) = positions[idx];

        fields.insert("ALBUMARTIST".to_string(), rel.artist.clone());
        fields.insert("ALBUM".to_string(), rel.title.clone());
        if let Some(y) = rel.year {
            fields.insert("DATE".to_string(), y.to_string());
        }
        fields.insert("TRACKNUMBER".to_string(), track_number.to_string());
        fields.insert("TRACKTOTAL".to_string(), total_tracks.to_string());
        fields.insert("DISCNUMBER".to_string(), disc_number.to_string());
        fields.insert("DISCTOTAL".to_string(), total_discs.to_string());

        if let Some(g) = genre_val {
            fields.insert("GENRE".to_string(), g.clone());
        }
        if let Some(s) = style_val {
            fields.insert("Style".to_string(), s.clone());
        }
        if let Some(ref lbl) = rel.label {
            fields.insert("LABEL".to_string(), lbl.clone());
        }
        if let Some(ref cat) = rel.catalog_number {
            fields.insert("CATALOGNUMBER".to_string(), cat.clone());
        }
        if let Some(ref c) = rel.country {
            fields.insert("COUNTRY".to_string(), c.clone());
        }
        fields.insert("DISCOGS_RELEASE_ID".to_string(), rel.release_id.to_string());
        if let Some(ref fmt) = rel.format {
            fields.insert("DISCOGS_FORMAT".to_string(), fmt.clone());
        }
        if let Some(ref bc) = rel.barcode {
            fields.insert("BARCODE".to_string(), bc.clone());
        }

        if let Some(track) = rel.tracklist.get(idx) {
            fields.insert("TITLE".to_string(), track.title.clone());
            fields.insert(
                "ARTIST".to_string(),
                track.artist.clone().unwrap_or_else(|| rel.artist.clone()),
            );
            if let Some(ref comp) = track.composer {
                fields.insert("COMPOSER".to_string(), comp.clone());
            }
            if let Some(ref mix) = track.mix_artist {
                fields.insert("MIXARTIST".to_string(), mix.clone());
            }
        } else {
            fields.insert("ARTIST".to_string(), rel.artist.clone());
        }

        out.push((path.clone(), fields));
    }
    out
}
