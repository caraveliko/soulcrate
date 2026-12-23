//! Anti-leecher filter.
//!
//! `SoulCrate` shares its library only with peers that themselves share music. Before
//! answering a peer's `SharesRequest`, `QueueUpload` or `PlaceInQueueRequest`, the
//! [`AntiLeecher`] decides whether the peer is a verified sharer:
//!
//! - **Allow**: the peer already proved it shares (probe or search results) and meets the
//!   configured thresholds, or is in the allowlist.
//! - **Deny**: the peer was verified as a leecher, or is in the blocklist.
//! - **Unknown**: no recent verdict; the peer manager probes the peer with a
//!   `SharesRequest` and records the outcome in a TTL cache.

use crate::protocol::{SharedDirEntry, SharedFileEntry};
use crate::session::normalize_username;
use serde::{Deserialize, Serialize};
use soulcrate_core::AudioFormat;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

/// Minimum number of shared audio files required by default.
const DEFAULT_MIN_SHARED_FILES: usize = 1;
/// How long a peer verdict stays valid by default.
const DEFAULT_CACHE_TTL: Duration = Duration::from_secs(12 * 60 * 60);
/// Timeout for probing a peer's shared file list by default.
const DEFAULT_VERIFY_TIMEOUT: Duration = Duration::from_secs(6);

/// Configuration of the anti-leecher filter.
#[derive(Debug, Clone)]
pub struct AntiLeecherConfig {
    /// Enables the filter. When disabled every peer is allowed.
    pub enabled: bool,
    /// Minimum number of shared audio files a peer must offer.
    pub min_shared_files: usize,
    /// Minimum number of shared folders containing audio files.
    pub min_shared_folders: usize,
    /// Minimum total size (bytes) of the shared audio files.
    pub min_shared_bytes: u64,
    /// How long a verification verdict is cached before probing again.
    pub cache_ttl: Duration,
    /// Timeout waiting for a peer's `SharesResponse` during verification.
    pub verify_timeout: Duration,
    /// Peers allowed without verification (case-insensitive).
    pub allowlist: HashSet<String>,
    /// Peers always denied (case-insensitive).
    pub blocklist: HashSet<String>,
}

impl Default for AntiLeecherConfig {
    fn default() -> Self {
        let enabled = std::env::var("SOULCRATE_SOULSEEK_ANTILEECH")
            .ok()
            .is_none_or(|value| {
                !matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "0" | "false" | "off" | "no"
                )
            });
        let min_shared_files = std::env::var("SOULCRATE_SOULSEEK_MIN_SHARED_FILES")
            .ok()
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_MIN_SHARED_FILES);
        Self {
            enabled,
            min_shared_files,
            min_shared_folders: 0,
            min_shared_bytes: 0,
            cache_ttl: DEFAULT_CACHE_TTL,
            verify_timeout: DEFAULT_VERIFY_TIMEOUT,
            allowlist: env_username_list("SOULCRATE_SOULSEEK_ALLOW"),
            blocklist: env_username_list("SOULCRATE_SOULSEEK_BLOCK"),
        }
    }
}

fn env_username_list(key: &str) -> HashSet<String> {
    std::env::var(key)
        .map(|value| {
            value
                .split(',')
                .map(normalize_username)
                .filter(|name| !name.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Counts of a peer's shared music, extracted from `SharesResponse` or search results.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SharedLibraryStats {
    pub audio_files: usize,
    pub folders: usize,
    pub total_bytes: u64,
}

impl SharedLibraryStats {
    /// Computes stats from a `SharesResponse` (public + private/`locked` folders).
    #[must_use]
    pub fn from_dirs(dirs: &[SharedDirEntry], private_dirs: &[SharedDirEntry]) -> Self {
        let mut stats = Self::default();
        for dir in dirs.iter().chain(private_dirs) {
            let mut dir_has_audio = false;
            for file in &dir.files {
                if is_audio_entry(file) {
                    stats.audio_files += 1;
                    stats.total_bytes = stats.total_bytes.saturating_add(file.size);
                    dir_has_audio = true;
                }
            }
            if dir_has_audio {
                stats.folders += 1;
            }
        }
        stats
    }

    /// Computes stats from the files of a `FileSearchResponse` (full virtual paths).
    #[must_use]
    pub fn from_search_files(files: &[SharedFileEntry]) -> Self {
        let mut stats = Self::default();
        let mut folders = HashSet::new();
        for file in files {
            if !is_audio_entry(file) {
                continue;
            }
            stats.audio_files += 1;
            stats.total_bytes = stats.total_bytes.saturating_add(file.size);
            if let Some((dir, _)) = file.filename.rsplit_once(['\\', '/']) {
                folders.insert(dir.to_ascii_lowercase());
            }
        }
        stats.folders = folders.len();
        stats
    }

    /// Returns whether these stats satisfy the configured thresholds.
    #[must_use]
    pub const fn meets(&self, config: &AntiLeecherConfig) -> bool {
        self.audio_files >= config.min_shared_files
            && self.folders >= config.min_shared_folders
            && self.total_bytes >= config.min_shared_bytes
    }
}

fn entry_extension(entry: &SharedFileEntry) -> String {
    let ext = entry.ext.trim();
    if !ext.is_empty() {
        return ext.to_ascii_lowercase();
    }
    // Modern clients leave the deprecated `ext` field empty; derive it from the filename.
    let basename = entry
        .filename
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(entry.filename.as_str());
    basename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_audio_entry(entry: &SharedFileEntry) -> bool {
    let ext = entry_extension(entry);
    !ext.is_empty() && AudioFormat::from_extension(&ext).is_some()
}

/// Result of consulting the anti-leecher filter for a peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareAccessDecision {
    /// The peer may browse and download our shares.
    Allow,
    /// The peer must not browse or download our shares.
    Deny,
    /// No recent verdict; the caller should verify the peer's shared files.
    Unknown,
}

#[derive(Debug, Clone)]
struct CachedPeer {
    /// `Some(stats)` if the peer answered with its shared files, `None` if the probe failed.
    verdict: Option<SharedLibraryStats>,
    checked_at: Instant,
}

impl CachedPeer {
    fn is_fresh(&self, ttl: Duration) -> bool {
        self.checked_at.elapsed() < ttl
    }

    fn allows(&self, config: &AntiLeecherConfig) -> bool {
        self.verdict.is_some_and(|stats| stats.meets(config))
    }
}

/// Serialisable runtime configuration of the anti-leecher filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntiLeecherSettings {
    pub enabled: bool,
    pub min_shared_files: usize,
    pub min_shared_folders: usize,
    pub min_shared_bytes: u64,
    pub cache_ttl_secs: u64,
    pub verify_timeout_secs: u64,
    pub allowlist: Vec<String>,
    pub blocklist: Vec<String>,
}

impl Default for AntiLeecherSettings {
    fn default() -> Self {
        Self::from_config(&AntiLeecherConfig::default())
    }
}

impl AntiLeecherSettings {
    /// Builds serialisable settings from a runtime config.
    #[must_use]
    pub fn from_config(config: &AntiLeecherConfig) -> Self {
        let mut allowlist: Vec<String> = config.allowlist.iter().cloned().collect();
        allowlist.sort();
        let mut blocklist: Vec<String> = config.blocklist.iter().cloned().collect();
        blocklist.sort();
        Self {
            enabled: config.enabled,
            min_shared_files: config.min_shared_files,
            min_shared_folders: config.min_shared_folders,
            min_shared_bytes: config.min_shared_bytes,
            cache_ttl_secs: config.cache_ttl.as_secs().max(1),
            verify_timeout_secs: config.verify_timeout.as_secs().max(1),
            allowlist,
            blocklist,
        }
    }

    /// Converts settings into a normalised runtime config.
    #[must_use]
    pub fn to_config(&self) -> AntiLeecherConfig {
        let normalise = |items: &[String]| -> HashSet<String> {
            items
                .iter()
                .map(|name| normalize_username(name))
                .filter(|name| !name.is_empty())
                .collect()
        };
        AntiLeecherConfig {
            enabled: self.enabled,
            min_shared_files: self.min_shared_files,
            min_shared_folders: self.min_shared_folders,
            min_shared_bytes: self.min_shared_bytes,
            cache_ttl: Duration::from_secs(self.cache_ttl_secs.max(1)),
            verify_timeout: Duration::from_secs(self.verify_timeout_secs.max(1)),
            allowlist: normalise(&self.allowlist),
            blocklist: normalise(&self.blocklist),
        }
    }
}

/// Snapshot of the anti-leecher configuration and cache state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntiLeecherStatus {
    pub settings: AntiLeecherSettings,
    pub cached_verdicts: usize,
}

/// TTL cache of peer sharing verdicts plus allowlist/blocklist handling.
#[derive(Debug)]
pub struct AntiLeecher {
    config: RwLock<AntiLeecherConfig>,
    peers: Mutex<HashMap<String, CachedPeer>>,
}

impl AntiLeecher {
    #[must_use]
    pub fn new(config: AntiLeecherConfig) -> Self {
        Self {
            config: RwLock::new(config),
            peers: Mutex::new(HashMap::new()),
        }
    }

    /// Creates a filter that allows every peer without checks.
    #[must_use]
    pub fn disabled() -> Self {
        Self::new(AntiLeecherConfig {
            enabled: false,
            ..AntiLeecherConfig::default()
        })
    }

    #[must_use]
    pub fn config(&self) -> AntiLeecherConfig {
        self.config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .enabled
    }

    /// Replaces the runtime configuration and clears cached verdicts so the new
    /// thresholds apply immediately to every peer.
    pub fn replace_config(&self, config: AntiLeecherConfig) {
        *self.config.write().unwrap_or_else(PoisonError::into_inner) = config;
        self.clear_cache();
    }

    /// Returns the current configuration together with the number of cached verdicts.
    #[must_use]
    pub fn status(&self) -> AntiLeecherStatus {
        let config = self.config();
        AntiLeecherStatus {
            settings: AntiLeecherSettings::from_config(&config),
            cached_verdicts: self.cached_peers(),
        }
    }

    fn peers(&self) -> std::sync::MutexGuard<'_, HashMap<String, CachedPeer>> {
        self.peers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the access decision for `username` without performing any network I/O.
    #[must_use]
    pub fn decision(&self, username: &str) -> ShareAccessDecision {
        let config = self.config();
        if !config.enabled {
            return ShareAccessDecision::Allow;
        }
        let key = normalize_username(username);
        if key.is_empty() {
            return ShareAccessDecision::Deny;
        }
        if config.allowlist.contains(&key) {
            return ShareAccessDecision::Allow;
        }
        if config.blocklist.contains(&key) {
            return ShareAccessDecision::Deny;
        }
        let peers = self.peers();
        match peers.get(&key) {
            Some(entry) if entry.is_fresh(config.cache_ttl) => {
                if entry.allows(&config) {
                    ShareAccessDecision::Allow
                } else {
                    ShareAccessDecision::Deny
                }
            }
            _ => ShareAccessDecision::Unknown,
        }
    }

    /// Records the outcome of verifying a peer (`None` = probe failed/timed out) and
    /// returns whether the peer is allowed to access our library.
    pub fn record_verification(&self, username: &str, verdict: Option<SharedLibraryStats>) -> bool {
        let config = self.config();
        if !config.enabled {
            return true;
        }
        let key = normalize_username(username);
        if key.is_empty() {
            return false;
        }
        let allowed = verdict.is_some_and(|stats| stats.meets(&config));
        self.peers().insert(
            key,
            CachedPeer {
                verdict: if allowed { verdict } else { None },
                checked_at: Instant::now(),
            },
        );
        allowed
    }

    /// Opportunistically records a verified sharer when a peer returned search results
    /// that already satisfy the thresholds. Never downgrades an existing verdict.
    pub fn record_search_evidence(&self, username: &str, stats: SharedLibraryStats) -> bool {
        let config = self.config();
        if !config.enabled {
            return true;
        }
        let key = normalize_username(username);
        if key.is_empty() || config.blocklist.contains(&key) {
            return false;
        }
        if !stats.meets(&config) {
            return false;
        }
        self.peers().insert(
            key,
            CachedPeer {
                verdict: Some(stats),
                checked_at: Instant::now(),
            },
        );
        true
    }

    /// Forgets a cached verdict so the peer is verified again on its next request.
    pub fn forget(&self, username: &str) {
        self.peers().remove(&normalize_username(username));
    }

    /// Clears the verdict cache and returns the number of dropped entries.
    pub fn clear_cache(&self) -> usize {
        let mut peers = self.peers();
        let removed = peers.len();
        peers.clear();
        removed
    }

    /// Number of peers with a cached verdict.
    #[must_use]
    pub fn cached_peers(&self) -> usize {
        self.peers().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64, ext: &str) -> SharedFileEntry {
        SharedFileEntry {
            filename: name.to_string(),
            size,
            ext: ext.to_string(),
            attrs: Vec::new(),
        }
    }

    #[test]
    fn stats_count_audio_files_using_filename_when_ext_is_empty() {
        let dirs = vec![
            SharedDirEntry {
                dir_name: "@@music\\Album".to_string(),
                files: vec![
                    file("@@music\\Album\\01.flac", 10, ""),
                    file("@@music\\Album\\cover.jpg", 1, ""),
                ],
            },
            SharedDirEntry {
                dir_name: "@@music\\Empty".to_string(),
                files: vec![file("@@music\\Empty\\notes.txt", 1, "txt")],
            },
        ];
        let private_dirs = vec![SharedDirEntry {
            dir_name: "@@private".to_string(),
            files: vec![file("@@private\\02.mp3", 5, "mp3")],
        }];
        let stats = SharedLibraryStats::from_dirs(&dirs, &private_dirs);
        assert_eq!(stats.audio_files, 2);
        assert_eq!(stats.folders, 2);
        assert_eq!(stats.total_bytes, 15);
    }

    #[test]
    fn search_evidence_meets_thresholds() {
        let stats = SharedLibraryStats::from_search_files(&[
            file("@@music\\A\\01.flac", 10, ""),
            file("@@music\\A\\02.flac", 10, ""),
            file("@@music\\A\\readme.txt", 1, "txt"),
        ]);
        assert_eq!(stats.audio_files, 2);
        assert_eq!(stats.folders, 1);
        assert_eq!(stats.total_bytes, 20);
    }

    #[test]
    fn config_thresholds_and_lists_work() {
        let config = AntiLeecherConfig {
            enabled: true,
            min_shared_files: 2,
            min_shared_folders: 1,
            min_shared_bytes: 10,
            cache_ttl: Duration::from_secs(60),
            verify_timeout: Duration::from_millis(100),
            allowlist: HashSet::from(["friend".to_string()]),
            blocklist: HashSet::from(["enemy".to_string()]),
        };
        let filter = AntiLeecher::new(config);

        assert_eq!(filter.decision("Friend"), ShareAccessDecision::Allow);
        assert_eq!(filter.decision("enemy"), ShareAccessDecision::Deny);
        assert_eq!(filter.decision("stranger"), ShareAccessDecision::Unknown);

        assert!(!filter.record_verification(
            "stranger",
            Some(SharedLibraryStats {
                audio_files: 1,
                folders: 1,
                total_bytes: 100,
            }),
        ));
        assert_eq!(filter.decision("stranger"), ShareAccessDecision::Deny);

        assert!(filter.record_verification(
            "stranger",
            Some(SharedLibraryStats {
                audio_files: 3,
                folders: 2,
                total_bytes: 100,
            }),
        ));
        assert_eq!(filter.decision("stranger"), ShareAccessDecision::Allow);
    }

    #[test]
    fn search_evidence_can_allow_and_never_downgrades_to_deny_allowlist() {
        let config = AntiLeecherConfig {
            enabled: true,
            min_shared_files: 1,
            min_shared_folders: 0,
            min_shared_bytes: 0,
            cache_ttl: Duration::from_secs(60),
            verify_timeout: Duration::from_millis(100),
            allowlist: HashSet::new(),
            blocklist: HashSet::from(["blocked".to_string()]),
        };
        let filter = AntiLeecher::new(config);
        let stats = SharedLibraryStats {
            audio_files: 1,
            folders: 1,
            total_bytes: 10,
        };
        assert!(filter.record_search_evidence("Sharerlover", stats));
        assert_eq!(filter.decision("sharerlover"), ShareAccessDecision::Allow);
        assert!(!filter.record_search_evidence("blocked", stats));
        assert_eq!(filter.decision("blocked"), ShareAccessDecision::Deny);
        assert_eq!(filter.cached_peers(), 1);
        assert_eq!(filter.clear_cache(), 1);
        assert_eq!(filter.decision("sharerlover"), ShareAccessDecision::Unknown);
    }

    #[test]
    fn disabled_filter_allows_everyone() {
        let filter = AntiLeecher::disabled();
        assert!(!filter.is_enabled());
        assert_eq!(filter.decision("anyone"), ShareAccessDecision::Allow);
        assert!(filter.record_verification("anyone", None));
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn settings_roundtrip_and_replace_config_updates_status() {
        let filter = AntiLeecher::disabled();
        let settings = AntiLeecherSettings {
            enabled: true,
            min_shared_files: 7,
            min_shared_folders: 2,
            min_shared_bytes: 1024,
            cache_ttl_secs: 120,
            verify_timeout_secs: 5,
            allowlist: vec!["Friend".to_string()],
            blocklist: vec!["Enemy".to_string()],
        };
        filter.replace_config(settings.to_config());
        let status = filter.status();
        assert!(status.settings.enabled);
        assert_eq!(status.settings.min_shared_files, 7);
        assert_eq!(status.settings.min_shared_folders, 2);
        assert_eq!(status.settings.min_shared_bytes, 1024);
        assert_eq!(status.settings.allowlist, vec!["friend".to_string()]);
        assert_eq!(status.settings.blocklist, vec!["enemy".to_string()]);
        assert_eq!(filter.decision("Friend"), ShareAccessDecision::Allow);
        assert_eq!(filter.decision("enemy"), ShareAccessDecision::Deny);
        let encoded = serde_json::to_string(&status.settings).unwrap();
        let decoded: AntiLeecherSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, status.settings);
    }
}
