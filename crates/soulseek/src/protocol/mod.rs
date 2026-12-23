//! Binary codec for the Soulseek peer-to-peer protocol.
//!
//! The implementation follows the publicly documented `SLSKPROTOCOL` specification
//! (as used by Nicotine+ and other interoperable clients). The module is split by
//! wire scope:
//!
//! - [`codec`]: framing, primitive readers/writers and IPv4 encoding.
//! - [`server`]: messages exchanged with the Soulseek server.
//! - [`peer`]: peer-init handshakes and peer-to-peer (`P`) messages.
//! - [`distributed`]: messages of the distributed search network (`D`).

mod codec;
mod distributed;
mod peer;
mod server;

pub use codec::{
    FrameReader, MAX_COLLECTION_ITEMS, MAX_FRAME_SIZE, MAX_STRING_LEN, read_frame, read_raw_u32,
    read_raw_u64, write_frame, write_raw_u32, write_raw_u64,
};
pub use distributed::{DistributedMessage, decode_distributed_message, encode_distributed_message};
pub use peer::{
    PeerConnType, PeerInitMessage, PeerMessage, decode_peer_init, decode_peer_message,
    encode_peer_init, encode_peer_message,
};
pub use server::{
    PossibleParent, RoomSummaryInfo, RoomUserInfo, ServerMessage, WatchedUserStats,
    decode_server_message, encode_server_message, login_checksum,
};

/// Soulseek user status code: offline.
pub const USER_STATUS_OFFLINE: u32 = 0;
/// Soulseek user status code: away.
pub const USER_STATUS_AWAY: u32 = 1;
/// Soulseek user status code: online.
pub const USER_STATUS_ONLINE: u32 = 2;

/// File attribute code: bitrate in kbps.
pub const ATTR_BITRATE: u32 = 0;
/// File attribute code: duration in seconds.
pub const ATTR_DURATION: u32 = 1;
/// File attribute code: variable bitrate flag (`0` or `1`).
pub const ATTR_VBR: u32 = 2;
/// File attribute code: sample rate in Hz.
pub const ATTR_SAMPLE_RATE: u32 = 4;
/// File attribute code: bit depth in bits.
pub const ATTR_BIT_DEPTH: u32 = 5;

/// `TransferRequest` direction: we download from the peer (legacy request flow).
pub const TRANSFER_DIRECTION_DOWNLOAD: u32 = 0;
/// `TransferRequest` direction: the peer wants to upload a file to us.
pub const TRANSFER_DIRECTION_UPLOAD: u32 = 1;

/// A single Soulseek file attribute (`code`/`value` pair).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedFileAttr {
    pub code: u32,
    pub value: u32,
}

impl SharedFileAttr {
    #[must_use]
    pub const fn new(code: u32, value: u32) -> Self {
        Self { code, value }
    }
}

/// A file entry shared with (or advertised to) a peer.
///
/// `filename` always holds the full virtual path using backslashes, e.g.
/// `@@music\Artist\Album\01 - Track.flac`. On the wire, `SharesResponse`/`FileSearchResponse`
/// carry the basename only (the folder is sent separately); the codec strips and re-joins
/// the folder automatically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedFileEntry {
    pub filename: String,
    pub size: u64,
    pub ext: String,
    pub attrs: Vec<SharedFileAttr>,
}

impl SharedFileEntry {
    #[must_use]
    pub fn attr(&self, code: u32) -> Option<u32> {
        self.attrs.iter().find(|a| a.code == code).map(|a| a.value)
    }
}

/// A virtual shared folder and its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDirEntry {
    pub dir_name: String,
    pub files: Vec<SharedFileEntry>,
}

/// Splits a full virtual path into `(folder, basename)` for wire encoding.
pub(crate) fn split_virtual_path(path: &str) -> (&str, &str) {
    match path.rsplit_once('\\') {
        Some((dir, base)) => (dir, base),
        None => match path.rsplit_once('/') {
            Some((dir, base)) => (dir, base),
            None => ("", path),
        },
    }
}

/// Joins a wire folder path and basename into a full virtual path.
pub(crate) fn join_virtual_path(dir_name: &str, basename: &str) -> String {
    if dir_name.is_empty() {
        return basename.to_string();
    }
    if basename.starts_with(dir_name) {
        return basename.to_string();
    }
    let trimmed = dir_name.trim_end_matches(['\\', '/']);
    format!("{trimmed}\\{basename}")
}
