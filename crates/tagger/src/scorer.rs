use soulcrate_core::{
    DiscogsRelease, LocalAlbumFingerprint, MatchDecision, MatchScoreBreakdown, ReleaseMatcher,
    ScoredCandidate, normalize_key,
};
use strsim::{jaro_winkler, normalized_levenshtein};

pub const AUTO_ACCEPT_THRESHOLD: f32 = 0.85;
pub const MAX_REVIEW_CANDIDATES: usize = 5;
pub const DURATION_TOLERANCE_MS: u64 = 3_000;

/// Deterministic release scoring engine using `strsim` (Jaro-Winkler & Levenshtein)
/// and track duration tolerance (±3s).
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultReleaseMatcher;

impl DefaultReleaseMatcher {
    fn normalize_single(raw: &str, is_artist: bool) -> String {
        let key = if is_artist {
            normalize_key(raw, "")
        } else {
            normalize_key("", raw)
        };
        if is_artist {
            key.trim_end_matches("::").to_string()
        } else {
            key.trim_start_matches("::").to_string()
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn string_similarity(a: &str, b: &str) -> f32 {
        if a.is_empty() && b.is_empty() {
            return 1.0;
        }
        if a.is_empty() || b.is_empty() {
            return 0.0;
        }
        let jw = jaro_winkler(a, b) as f32;
        let lev = normalized_levenshtein(a, b) as f32;
        jw.max(lev)
    }

    #[allow(clippy::cast_precision_loss)]
    fn duration_similarity(local: &LocalAlbumFingerprint, candidate: &DiscogsRelease) -> f32 {
        let pairs = local.tracks.len().min(candidate.tracklist.len());
        if pairs == 0 {
            return 0.0;
        }

        let mut compared = 0usize;
        let mut within_tolerance = 0usize;

        for idx in 0..pairs {
            if let Some(cand_ms) = candidate.tracklist[idx].duration_ms {
                compared += 1;
                if local.tracks[idx].duration_ms.abs_diff(cand_ms) <= DURATION_TOLERANCE_MS {
                    within_tolerance += 1;
                }
            }
        }

        if compared == 0 {
            // Discogs release omitted all track durations: neutral score
            0.5
        } else {
            within_tolerance as f32 / compared as f32
        }
    }
}

impl ReleaseMatcher for DefaultReleaseMatcher {
    fn score_candidate(
        &self,
        local: &LocalAlbumFingerprint,
        candidate: &DiscogsRelease,
    ) -> MatchScoreBreakdown {
        let local_artist = Self::normalize_single(&local.artist, true);
        let cand_artist = Self::normalize_single(&candidate.artist, true);
        let artist_score = Self::string_similarity(&local_artist, &cand_artist);

        let local_album = Self::normalize_single(&local.album, false);
        let cand_album = Self::normalize_single(&candidate.title, false);
        let album_score = Self::string_similarity(&local_album, &cand_album);

        let local_count = local.tracks.len();
        let cand_count = candidate.tracklist.len();
        let track_count_score = if local_count == 0 || cand_count == 0 {
            0.0
        } else {
            match local_count.abs_diff(cand_count) {
                0 => 1.0,
                1 => 0.5,
                2 => 0.25,
                _ => 0.0,
            }
        };

        let duration_score = Self::duration_similarity(local, candidate);

        let total = (artist_score * 0.30)
            + (album_score * 0.30)
            + (track_count_score * 0.20)
            + (duration_score * 0.20);

        MatchScoreBreakdown {
            artist_score,
            album_score,
            track_count_score,
            duration_score,
            total: total.clamp(0.0, 1.0),
        }
    }

    fn rank_candidates(
        &self,
        local: &LocalAlbumFingerprint,
        candidates: &[DiscogsRelease],
    ) -> MatchDecision {
        if candidates.is_empty() {
            return MatchDecision::NoMatches;
        }

        let mut scored: Vec<ScoredCandidate> = candidates
            .iter()
            .cloned()
            .map(|release| {
                let breakdown = self.score_candidate(local, &release);
                ScoredCandidate { release, breakdown }
            })
            .collect();

        scored.sort_by(|a, b| {
            b.breakdown
                .total
                .partial_cmp(&a.breakdown.total)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        if let Some(best) = scored.first()
            && best.breakdown.total >= AUTO_ACCEPT_THRESHOLD
        {
            return MatchDecision::AutoAccept(Box::new(best.clone()));
        }

        let best_score = scored.first().map_or(0.0, |c| c.breakdown.total);
        scored.truncate(MAX_REVIEW_CANDIDATES);

        MatchDecision::NeedsManualReview {
            best_score,
            top_candidates: scored,
        }
    }
}
