use crate::antileech::AntiLeecherConfig;
use crate::backoff::BackoffPolicy;
use std::path::PathBuf;
use std::time::Duration;

/// Tunable runtime settings for [`crate::NativeSoulseekClient`].
#[derive(Debug, Clone)]
pub struct SoulseekClientConfig {
    /// Major client version sent in the `Login` message.
    pub client_version: u32,
    /// Minor client version sent in the `Login` message.
    pub client_minor_version: u32,
    /// Timeout for the TCP connection to the Soulseek server.
    pub connect_timeout: Duration,
    /// Timeout waiting for the `Login` response.
    pub login_timeout: Duration,
    /// Timeout waiting for a `GetPeerAddress` response.
    pub peer_address_timeout: Duration,
    /// Timeout for a direct TCP connection to a peer.
    pub direct_peer_timeout: Duration,
    /// Timeout waiting for NAT-traversal (`PierceFirewall`) after `ConnectToPeer`.
    pub pierce_timeout: Duration,
    /// Interval between keepalive `Ping` messages sent to the server.
    pub keepalive_interval: Duration,
    /// Reconnection policy after an unexpected server disconnect. `None` disables
    /// automatic reconnection.
    pub reconnect: Option<BackoffPolicy>,
    /// Maximum time to wait in a peer's upload queue for a `TransferRequest`.
    pub download_queue_timeout: Duration,
    /// Timeout waiting for the uploader to open the `F` connection.
    pub file_connect_timeout: Duration,
    /// Timeout for peer request/response exchanges (shares, browse, ...).
    pub peer_request_timeout: Duration,
    /// Root directory where in-progress (`*.soulcrate.part`) downloads are written.
    pub staging_root: PathBuf,
    /// Maximum number of simultaneous downloads.
    pub max_concurrent_downloads: usize,
    /// Maximum number of simultaneous downloads per peer.
    pub max_per_peer: usize,
    /// Optional global download bandwidth cap in bytes per second.
    pub max_download_bps: Option<u64>,
    /// Retries per download attempt before marking it as failed.
    pub max_retries: u32,
    /// Anti-leecher policy: only share the library with peers that share music.
    pub anti_leecher: AntiLeecherConfig,
    /// Maximum number of simultaneous uploads served to peers.
    pub max_upload_slots: usize,
    /// Optional global upload bandwidth cap in bytes per second.
    pub max_upload_bps: Option<u64>,
}

impl Default for SoulseekClientConfig {
    fn default() -> Self {
        let staging_root = std::env::var("SOULCRATE_STAGING_DIR")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map_or_else(|| PathBuf::from("./staging"), PathBuf::from);
        Self {
            client_version: 160,
            client_minor_version: 1,
            connect_timeout: Duration::from_secs(20),
            login_timeout: Duration::from_secs(20),
            peer_address_timeout: Duration::from_secs(10),
            direct_peer_timeout: Duration::from_secs(6),
            pierce_timeout: Duration::from_secs(20),
            keepalive_interval: Duration::from_secs(45),
            reconnect: Some(BackoffPolicy::new(
                Duration::from_secs(2),
                Duration::from_secs(120),
            )),
            download_queue_timeout: Duration::from_secs(15 * 60),
            file_connect_timeout: Duration::from_secs(60),
            peer_request_timeout: Duration::from_secs(30),
            staging_root,
            max_concurrent_downloads: 4,
            max_per_peer: 1,
            max_download_bps: None,
            max_retries: 5,
            anti_leecher: AntiLeecherConfig::default(),
            max_upload_slots: 2,
            max_upload_bps: None,
        }
    }
}
