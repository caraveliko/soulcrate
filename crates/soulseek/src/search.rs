use crate::protocol::{ATTR_BITRATE, ATTR_DURATION, SharedFileEntry};
use serde::{Deserialize, Serialize};
use soulcrate_core::{AudioFormat, SoulseekFileEntry};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Expiration time for a registered search and its collected results.
const SEARCH_TTL: Duration = Duration::from_secs(30 * 60);
/// Maximum number of album groups retained per search.
const MAX_GROUPS_PER_SEARCH: usize = 500;

/// An album-sized group of files offered by a single peer folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumSearchGroup {
    pub username: String,
    pub folder: String,
    /// Audio files of the group (the album tracks). Only these feed
    /// `total_size_bytes`, `is_lossless` and `score`.
    pub files: Vec<SoulseekFileEntry>,
    /// Non-audio files of the same folder (`.cue`, `.log`, `.m3u`, covers…) that
    /// used to be dropped by the aggregator. They ride along so enqueueing "the
    /// album" keeps e.g. the CUE sheet of a FLAC image (LOTE N6b).
    pub sidecars: Vec<SoulseekFileEntry>,
    pub total_size_bytes: u64,
    pub is_lossless: bool,
    pub free_slots: bool,
    pub avg_speed_bps: u32,
    pub queue_length: u32,
    pub score: u32,
}

/// A group is lossless only when it has audio files and *all* of them are
/// lossless: one FLAC next to nine MP3s is not a lossless album (LOTE N6b,
/// fixes the misleading «any» semantics). An empty audio group is never
/// lossless. Ingest guarantees `files` only holds audio entries (non-audio is
/// filtered before grouping and kept as sidecars), so the extension lookup
/// always resolves here; `is_some_and` keeps the helper robust on any input.
fn group_is_lossless(files: &[SoulseekFileEntry]) -> bool {
    !files.is_empty()
        && files.iter().all(|f| {
            AudioFormat::from_extension(&f.extension).is_some_and(AudioFormat::is_lossless)
        })
}

/// Converts a wire `SharedFileEntry` into the public `SoulseekFileEntry` model.
#[must_use]
pub(crate) fn to_soulseek_entry(entry: &SharedFileEntry) -> SoulseekFileEntry {
    let extension = if entry.ext.trim().is_empty() {
        entry
            .filename
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default()
    } else {
        entry.ext.trim().to_ascii_lowercase()
    };
    SoulseekFileEntry {
        path: entry.filename.clone(),
        size_bytes: entry.size,
        extension,
        bitrate_kbps: entry.attr(ATTR_BITRATE),
        duration_secs: entry.attr(ATTR_DURATION),
    }
}

#[derive(Debug)]
struct SearchBucket {
    groups: Vec<AlbumSearchGroup>,
    created_at: Instant,
}

impl SearchBucket {
    fn new() -> Self {
        Self {
            groups: Vec::new(),
            created_at: Instant::now(),
        }
    }
}

#[derive(Debug, Default)]
pub struct SearchAggregator {
    token_to_search: HashMap<u32, Uuid>,
    results: HashMap<Uuid, SearchBucket>,
}

impl SearchAggregator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new search token, pruning expired searches and stale tokens.
    pub fn register_search(&mut self, token: u32, search_id: Uuid) {
        self.prune_expired();
        self.token_to_search.insert(token, search_id);
        self.results.insert(search_id, SearchBucket::new());
    }

    fn prune_expired(&mut self) {
        let now = Instant::now();
        self.results
            .retain(|_, bucket| now.duration_since(bucket.created_at) < SEARCH_TTL);
        self.token_to_search
            .retain(|_, search_id| self.results.contains_key(search_id));
    }

    fn parent_folder(raw_path: &str) -> String {
        let normalized = raw_path.replace('\\', "/");
        match normalized.rsplit_once('/') {
            Some((dir, _)) => dir.to_string(),
            None => String::new(),
        }
    }

    fn score_group(
        is_lossless: bool,
        free_slots: bool,
        queue_length: u32,
        avg_speed_bps: u32,
        file_count: usize,
    ) -> u32 {
        let mut score = 0u32;
        if is_lossless {
            score += 40;
        }
        if free_slots {
            score += 25;
        }
        if queue_length == 0 {
            score += 15;
        } else if queue_length <= 5 {
            score += 8;
        }
        if avg_speed_bps >= 1_000_000 {
            score += 15;
        } else if avg_speed_bps >= 250_000 {
            score += 8;
        }
        if file_count >= 3 {
            score += 5;
        }
        score
    }

    /// Ingests a `FileSearchResponse` from a peer, groups audio files by
    /// `(username, folder)`, attaches the non-audio files of the same folder as
    /// `sidecars` (LOTE N6b), scores each album group, replaces stale duplicates from the
    /// same peer/folder and returns `(search_id, added_groups_count)` if `token` is known.
    /// Folders without audio files never become a group, so their sidecars are dropped.
    #[allow(clippy::too_many_arguments)]
    pub fn ingest_response(
        &mut self,
        token: u32,
        username: &str,
        files: &[SharedFileEntry],
        free_slots: bool,
        avg_speed_bps: u32,
        queue_length: u32,
    ) -> Option<(Uuid, usize)> {
        let search_id = *self.token_to_search.get(&token)?;
        let mut by_folder: HashMap<String, Vec<SoulseekFileEntry>> = HashMap::new();
        let mut sidecars_by_folder: HashMap<String, Vec<SoulseekFileEntry>> = HashMap::new();

        for f in files {
            let entry = to_soulseek_entry(f);
            let folder = Self::parent_folder(&entry.path);
            if AudioFormat::from_extension(&entry.extension).is_none() {
                // Non-audio (`.cue`, `.log`, `.m3u`, covers…) is kept as a sidecar of
                // the folder's audio group instead of being silently dropped.
                sidecars_by_folder.entry(folder).or_default().push(entry);
                continue;
            }
            by_folder.entry(folder).or_default().push(entry);
        }

        let added = by_folder.len();
        if added == 0 {
            return Some((search_id, 0));
        }

        let bucket = self
            .results
            .entry(search_id)
            .or_insert_with(SearchBucket::new);
        for (folder, mut group_files) in by_folder {
            group_files.sort_by(|a, b| a.path.cmp(&b.path));
            let mut sidecars = sidecars_by_folder.remove(&folder).unwrap_or_default();
            sidecars.sort_by(|a, b| a.path.cmp(&b.path));
            // Scoring, size and lossless semantics keep using ONLY the audio files.
            let total_size_bytes: u64 = group_files.iter().map(|f| f.size_bytes).sum();
            let is_lossless = group_is_lossless(&group_files);
            let score = Self::score_group(
                is_lossless,
                free_slots,
                queue_length,
                avg_speed_bps,
                group_files.len(),
            );

            // The same peer can answer several times for the same folder; keep one group
            // (the freshest answer wins, sidecars included).
            bucket
                .groups
                .retain(|g| !(g.username == username && g.folder == folder));
            bucket.groups.push(AlbumSearchGroup {
                username: username.to_string(),
                folder,
                files: group_files,
                sidecars,
                total_size_bytes,
                is_lossless,
                free_slots,
                avg_speed_bps,
                queue_length,
                score,
            });
        }

        bucket.groups.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.avg_speed_bps.cmp(&a.avg_speed_bps))
                .then_with(|| a.queue_length.cmp(&b.queue_length))
                .then_with(|| a.username.cmp(&b.username))
        });
        bucket.groups.truncate(MAX_GROUPS_PER_SEARCH);

        Some((search_id, added))
    }

    #[must_use]
    pub fn get_results(&self, search_id: Uuid) -> Vec<AlbumSearchGroup> {
        self.results
            .get(&search_id)
            .map(|bucket| bucket.groups.clone())
            .unwrap_or_default()
    }

    /// Removes expired searches; returns the number of searches dropped.
    pub fn prune(&mut self) -> usize {
        let before = self.results.len();
        self.prune_expired();
        before - self.results.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, ext: &str, size: u64) -> SoulseekFileEntry {
        SoulseekFileEntry {
            path: path.to_string(),
            size_bytes: size,
            extension: ext.to_string(),
            bitrate_kbps: None,
            duration_secs: None,
        }
    }

    /// LOTE N6b regression: the «any» semantics labelled a mixed group
    /// (1 FLAC + 9 MP3) as lossless; now it requires *all* audio files.
    #[test]
    fn mixed_flac_mp3_group_is_not_lossless() {
        let mixed = [
            entry("@@m\\Album\\01.flac", "flac", 30_000_000),
            entry("@@m\\Album\\02.mp3", "mp3", 8_000_000),
            entry("@@m\\Album\\03.mp3", "mp3", 9_000_000),
        ];
        assert!(!group_is_lossless(&mixed));
    }

    #[test]
    fn all_lossless_group_is_lossless() {
        let flacs = [
            entry("@@m\\Album\\01.flac", "flac", 30_000_000),
            entry("@@m\\Album\\02.wav", "wav", 30_000_000),
            entry("@@m\\Album\\03.alac", "alac", 30_000_000),
        ];
        assert!(group_is_lossless(&flacs));
    }

    #[test]
    fn single_lossy_group_is_not_lossless() {
        assert!(!group_is_lossless(&[entry(
            "@@m\\Album\\01.mp3",
            "mp3",
            8_000_000
        )]));
    }

    /// An empty audio group is never lossless (guard `!files.is_empty()`).
    #[test]
    fn empty_audio_group_is_not_lossless() {
        assert!(!group_is_lossless(&[]));
    }

    /// Robustness: a non-audio entry (which ingest filters out before grouping)
    /// never counts as lossless even if it reaches the helper.
    #[test]
    fn non_audio_entries_do_not_make_a_group_lossless() {
        let with_cue = [
            entry("@@m\\Album\\01.flac", "flac", 30_000_000),
            entry("@@m\\Album\\01.cue", "cue", 1_000),
        ];
        assert!(!group_is_lossless(&with_cue));
    }
}
