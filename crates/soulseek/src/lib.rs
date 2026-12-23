//! Native Soulseek peer-to-peer client.
//!
//! The crate is organised in layers:
//!
//! - [`protocol`]: binary codec for the documented Soulseek protocol (server, peer-init,
//!   peer and distributed messages).
//! - [`antileech`]: filter that only shares the library with peers that share music.
//! - [`uploads`]: upload server (serves shared files to verified peers).
//! - [`session`]: Soulseek server session lifecycle (login, keepalive, reconnection).
//! - [`peer_manager`]: inbound/outbound peer connections (`P`/`F`/`D`), NAT traversal and
//!   peer message handling.
//! - [`search`] / [`shares`]: search result aggregation and the shared library index.
//! - [`transfer`] / [`scheduler`]: `F`-connection data plane, resume and download scheduling.
//! - [`client`]: [`NativeSoulseekClient`], the entry point implementing the
//!   `SoulseekClient` port.

pub mod antileech;
pub mod backoff;
pub mod client;
pub mod config;
pub mod peer_manager;
pub mod protocol;
pub mod scheduler;
pub mod search;
pub mod security;
mod session;
pub mod shares;
pub mod transfer;
pub mod uploads;

pub use antileech::{
    AntiLeecher, AntiLeecherConfig, AntiLeecherSettings, AntiLeecherStatus, ShareAccessDecision,
    SharedLibraryStats,
};
pub use backoff::BackoffPolicy;
pub use client::{NativeSoulseekClient, scan_shared_directories};
pub use config::SoulseekClientConfig;
pub use peer_manager::{NegotiatedFileTransfer, PeerManager};
pub use protocol::{
    ATTR_BIT_DEPTH, ATTR_BITRATE, ATTR_DURATION, ATTR_SAMPLE_RATE, ATTR_VBR, DistributedMessage,
    MAX_COLLECTION_ITEMS, MAX_FRAME_SIZE, MAX_STRING_LEN, PeerConnType, PeerInitMessage,
    PeerMessage, PossibleParent, RoomSummaryInfo, RoomUserInfo, ServerMessage, SharedDirEntry,
    SharedFileAttr, SharedFileEntry, TRANSFER_DIRECTION_DOWNLOAD, TRANSFER_DIRECTION_UPLOAD,
    USER_STATUS_AWAY, USER_STATUS_OFFLINE, USER_STATUS_ONLINE, WatchedUserStats,
    decode_distributed_message, decode_peer_init, decode_peer_message, decode_server_message,
    encode_distributed_message, encode_peer_init, encode_peer_message, encode_server_message,
    login_checksum, read_frame, read_raw_u32, read_raw_u64, write_frame, write_raw_u32,
    write_raw_u64,
};
pub use scheduler::{
    FileStreamOpener, FileStreamRequest, OpenedFileStream, TransferScheduler,
    TransferSchedulerConfig,
};
pub use search::{AlbumSearchGroup, SearchAggregator};
pub use security::{
    MAX_DECOMPRESSED_SIZE, compress_zlib, decompress_zlib_bounded, sanitize_remote_path,
};
pub use shares::{SharedIndex, UploadQueue};
pub use transfer::{
    BandwidthLimiter, SpeedMeter, connect_file_stream, download_from_file_stream,
    download_from_peer_addr, download_from_peer_with_limits,
};
