use crate::protocol::{
    ATTR_BIT_DEPTH, ATTR_BITRATE, ATTR_DURATION, ATTR_SAMPLE_RATE, PeerMessage, SharedDirEntry,
    SharedFileAttr, SharedFileEntry, encode_peer_message,
};
use soulcrate_core::{AudioFormat, CoreResult};
use soulcrate_db::SharedFileAudioMeta;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use walkdir::{DirEntry, WalkDir};

/// Pre-indexed and zlib-precompressed local shared music catalog for fast `SharesRequest`
/// replies and distributed search matching.
#[derive(Debug, Default)]
pub struct SharedIndex {
    dirs: Vec<SharedDirEntry>,
    virtual_to_local: HashMap<String, PathBuf>,
    cached_shares_frame: Vec<u8>,
}

impl SharedIndex {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn is_allowed_entry(entry: &DirEntry) -> bool {
        if entry.depth() == 0 {
            return true;
        }
        if entry.file_type().is_dir() {
            let name = entry.file_name().to_string_lossy();
            if name.starts_with('.') || name.eq_ignore_ascii_case("playlists") {
                return false;
            }
        }
        true
    }

    /// Scans `shared_dirs`, builds virtual Soulseek paths (`@@share\...`),
    /// and pre-compresses the `SharesResponse` frame. Returns `(dir_count, file_count)`.
    pub fn rebuild(&mut self, shared_dirs: &[PathBuf]) -> CoreResult<(usize, usize)> {
        self.rebuild_with_attrs(shared_dirs, &HashMap::new())
    }

    /// Like [`Self::rebuild`] but enriches each entry with the audio attributes found in
    /// `audio_meta` (keyed by local file path), so peers receive bitrate/duration/quality.
    pub fn rebuild_with_attrs(
        &mut self,
        shared_dirs: &[PathBuf],
        audio_meta: &HashMap<String, SharedFileAudioMeta>,
    ) -> CoreResult<(usize, usize)> {
        let mut by_dir: BTreeMap<String, Vec<SharedFileEntry>> = BTreeMap::new();
        let mut virtual_to_local = HashMap::new();
        let mut total_files = 0usize;

        for (root_idx, root) in shared_dirs.iter().enumerate() {
            if !root.is_dir() {
                continue;
            }
            let root_label = root
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("share{root_idx}"), str::to_owned);

            for entry in WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(Self::is_allowed_entry)
                .flatten()
            {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                    continue;
                };
                if AudioFormat::from_extension(ext).is_none() {
                    continue;
                }
                let Ok(rel) = path.strip_prefix(root) else {
                    continue;
                };
                let size = std::fs::metadata(path).map_or(0, |m| m.len());

                let rel_parts: Vec<String> = rel
                    .components()
                    .filter_map(|c| c.as_os_str().to_str().map(str::to_owned))
                    .collect();
                if rel_parts.is_empty() {
                    continue;
                }

                let virtual_file = format!("@@{root_label}\\{}", rel_parts.join("\\"));
                let virtual_dir = if rel_parts.len() > 1 {
                    format!(
                        "@@{root_label}\\{}",
                        rel_parts[..rel_parts.len() - 1].join("\\")
                    )
                } else {
                    format!("@@{root_label}")
                };

                virtual_to_local.insert(virtual_file.clone(), path.to_path_buf());
                let attrs = shared_file_attrs(
                    audio_meta
                        .get(&path.to_string_lossy().to_string())
                        .copied()
                        .unwrap_or_default(),
                );
                by_dir
                    .entry(virtual_dir)
                    .or_default()
                    .push(SharedFileEntry {
                        filename: virtual_file,
                        size,
                        ext: ext.to_ascii_lowercase(),
                        attrs,
                    });
                total_files += 1;
            }
        }

        let dirs: Vec<SharedDirEntry> = by_dir
            .into_iter()
            .map(|(dir_name, mut files)| {
                files.sort_by(|a, b| a.filename.cmp(&b.filename));
                SharedDirEntry { dir_name, files }
            })
            .collect();
        let dir_count = dirs.len();

        let frame = encode_peer_message(&PeerMessage::SharesResponse {
            dirs: dirs.clone(),
            private_dirs: Vec::new(),
        })?;
        self.dirs = dirs;
        self.virtual_to_local = virtual_to_local;
        self.cached_shares_frame = frame;

        Ok((dir_count, total_files))
    }

    #[must_use]
    pub fn cached_shares_frame(&self) -> &[u8] {
        &self.cached_shares_frame
    }

    #[must_use]
    pub fn resolve_virtual_path(&self, virtual_path: &str) -> Option<&PathBuf> {
        if let Some(path) = self.virtual_to_local.get(virtual_path) {
            return Some(path);
        }
        // Peers occasionally send forward slashes or mixed separators; normalize.
        let normalized = virtual_path.replace('/', "\\");
        self.virtual_to_local.get(&normalized)
    }

    #[must_use]
    pub fn dirs(&self) -> &[SharedDirEntry] {
        &self.dirs
    }

    /// Case-insensitive multi-term search over shared virtual filenames.
    #[must_use]
    pub fn search_local(&self, query: &str, max_results: usize) -> Vec<SharedFileEntry> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .filter(|t| !t.is_empty())
            .collect();
        if terms.is_empty() {
            return Vec::new();
        }

        let mut matches = Vec::new();
        for d in &self.dirs {
            for f in &d.files {
                let lower = f.filename.to_ascii_lowercase();
                if terms.iter().all(|t| lower.contains(t)) {
                    matches.push(f.clone());
                    if matches.len() >= max_results {
                        return matches;
                    }
                }
            }
        }
        matches
    }
}

fn shared_file_attrs(meta: SharedFileAudioMeta) -> Vec<SharedFileAttr> {
    let mut attrs = Vec::with_capacity(4);
    if let Some(bitrate) = meta.bitrate_kbps {
        attrs.push(SharedFileAttr::new(ATTR_BITRATE, bitrate));
    }
    if let Some(duration) = meta.duration_secs {
        attrs.push(SharedFileAttr::new(ATTR_DURATION, duration));
    }
    if let Some(sample_rate) = meta.sample_rate_hz {
        attrs.push(SharedFileAttr::new(ATTR_SAMPLE_RATE, sample_rate));
    }
    if let Some(bit_depth) = meta.bit_depth {
        attrs.push(SharedFileAttr::new(ATTR_BIT_DEPTH, bit_depth));
    }
    attrs
}

/// Fair FIFO upload queue tracking remote peer requests and 1-based queue positions.
#[derive(Debug, Default)]
pub struct UploadQueue {
    queue: VecDeque<(String, String)>,
}

impl UploadQueue {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, username: &str, virtual_path: &str) -> u32 {
        if let Some(pos) = self.place_in_queue(username, virtual_path) {
            return pos;
        }
        self.queue
            .push_back((username.to_string(), virtual_path.to_string()));
        u32::try_from(self.queue.len()).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub fn place_in_queue(&self, username: &str, virtual_path: &str) -> Option<u32> {
        self.queue
            .iter()
            .position(|(u, p)| u == username && p == virtual_path)
            .map(|idx| u32::try_from(idx + 1).unwrap_or(u32::MAX))
    }

    pub fn pop_next(&mut self) -> Option<(String, String)> {
        self.queue.pop_front()
    }

    /// Removes a pending upload request. Returns `true` if it was queued.
    pub fn remove(&mut self, username: &str, virtual_path: &str) -> bool {
        let Some(idx) = self
            .queue
            .iter()
            .position(|(u, p)| u == username && p == virtual_path)
        else {
            return false;
        };
        self.queue.remove(idx);
        true
    }

    /// Drops every pending upload request (used when the session is closed).
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

#[must_use]
pub fn is_shared_file_readable(path: &Path) -> bool {
    path.is_file()
}
