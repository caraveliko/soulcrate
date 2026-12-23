use super::codec::{
    MAX_STRING_LEN, check_collection_count, get_string, get_u8_checked, get_u32_checked,
    get_u64_checked, put_string,
};
use super::{
    SharedDirEntry, SharedFileAttr, SharedFileEntry, TRANSFER_DIRECTION_UPLOAD, join_virtual_path,
    split_virtual_path,
};
use crate::security::{MAX_DECOMPRESSED_SIZE, compress_zlib, decompress_zlib_bounded};
use bytes::{Buf, BufMut, BytesMut};
use soulcrate_core::{CoreError, CoreResult};

const CODE_SHARES_REQUEST: u32 = 4;
const CODE_SHARES_RESPONSE: u32 = 5;
const CODE_FILE_SEARCH_RESPONSE: u32 = 9;
const CODE_USER_INFO_REQUEST: u32 = 15;
const CODE_USER_INFO_RESPONSE: u32 = 16;
const CODE_TRANSFER_REQUEST: u32 = 40;
const CODE_TRANSFER_RESPONSE: u32 = 41;
const CODE_QUEUE_UPLOAD: u32 = 43;
const CODE_PLACE_IN_QUEUE_RESPONSE: u32 = 44;
const CODE_UPLOAD_FAILED: u32 = 46;
const CODE_UPLOAD_DENIED: u32 = 50;
const CODE_PLACE_IN_QUEUE_REQUEST: u32 = 51;

/// Connection types used by peer-init handshakes and `ConnectToPeer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerConnType {
    /// Peer-to-peer (`P`): search, shares, chat and transfer negotiation messages.
    Peer,
    /// File transfer (`F`): raw data stream for a single file.
    File,
    /// Distributed network (`D`): distributed search tree.
    Distributed,
}

impl PeerConnType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Peer => "P",
            Self::File => "F",
            Self::Distributed => "D",
        }
    }

    pub fn from_str_code(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "P" => Ok(Self::Peer),
            "F" => Ok(Self::File),
            "D" => Ok(Self::Distributed),
            other => Err(CoreError::Network(format!(
                "unknown Soulseek peer connection type: {other}"
            ))),
        }
    }
}

/// Peer-init handshake sent at the very beginning of an unframed peer connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerInitMessage {
    /// Code `0`: response to an indirect connection request (`ConnectToPeer`).
    PierceFirewall { token: u32 },
    /// Code `1`: direct connection request. The token is always `0` today.
    PeerInit {
        username: String,
        conn_type: PeerConnType,
        token: u32,
    },
}

/// Messages exchanged on a peer-to-peer (`P`) connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerMessage {
    SharesRequest,
    SharesResponse {
        dirs: Vec<SharedDirEntry>,
        private_dirs: Vec<SharedDirEntry>,
    },
    FileSearchResponse {
        username: String,
        token: u32,
        files: Vec<SharedFileEntry>,
        free_slots: bool,
        avg_speed: u32,
        queue_length: u32,
        locked_files: Vec<SharedFileEntry>,
    },
    UserInfoRequest,
    UserInfoResponse {
        description: String,
        has_picture: bool,
        total_uploads: u32,
        queue_size: u32,
        has_free_slots: bool,
    },
    TransferRequest {
        direction: u32,
        token: u32,
        filename: String,
        size: u64,
    },
    TransferResponse {
        token: u32,
        allowed: bool,
        size: Option<u64>,
        reason: Option<String>,
    },
    QueueUpload {
        filename: String,
    },
    PlaceInQueueResponse {
        filename: String,
        place: u32,
    },
    UploadFailed {
        filename: String,
    },
    UploadDenied {
        filename: String,
        reason: String,
    },
    PlaceInQueueRequest {
        filename: String,
    },
    Unknown {
        code: u32,
        payload: Vec<u8>,
    },
}
#[must_use]
pub fn encode_peer_init(msg: &PeerInitMessage) -> Vec<u8> {
    let mut buf = BytesMut::with_capacity(32);
    match msg {
        PeerInitMessage::PierceFirewall { token } => {
            buf.put_u8(0);
            buf.put_u32_le(*token);
        }
        PeerInitMessage::PeerInit {
            username,
            conn_type,
            token,
        } => {
            buf.put_u8(1);
            put_string(&mut buf, username);
            put_string(&mut buf, conn_type.as_str());
            buf.put_u32_le(*token);
        }
    }
    buf.to_vec()
}

pub fn decode_peer_init(mut payload: &[u8]) -> CoreResult<PeerInitMessage> {
    let code = get_u8_checked(&mut payload, "peer init code")?;
    match code {
        0 => {
            let token = get_u32_checked(&mut payload, "PierceFirewall token")?;
            Ok(PeerInitMessage::PierceFirewall { token })
        }
        1 => {
            let username = get_string(&mut payload)?;
            let conn_str = get_string(&mut payload)?;
            let conn_type = PeerConnType::from_str_code(&conn_str)?;
            let token = get_u32_checked(&mut payload, "PeerInit token").unwrap_or(0);
            Ok(PeerInitMessage::PeerInit {
                username,
                conn_type,
                token,
            })
        }
        other => Err(CoreError::Network(format!(
            "unknown peer init code: {other}"
        ))),
    }
}

fn get_bytes(buf: &mut &[u8], ctx: &str) -> CoreResult<Vec<u8>> {
    let len = get_u32_checked(buf, ctx)? as usize;
    if len > MAX_STRING_LEN {
        return Err(CoreError::PolicyViolation(format!(
            "{ctx} length {len} exceeds max {MAX_STRING_LEN}"
        )));
    }
    if buf.remaining() < len {
        return Err(CoreError::Network(format!("truncated bytes for {ctx}")));
    }
    let out = buf[..len].to_vec();
    buf.advance(len);
    Ok(out)
}

/// Derives the wire basename for an entry that belongs to `dir_name`.
fn wire_basename<'a>(dir_name: &str, filename: &'a str) -> &'a str {
    if !dir_name.is_empty() {
        for sep in ['\\', '/'] {
            if let Some(rest) = filename
                .strip_prefix(dir_name)
                .and_then(|r| r.strip_prefix(sep))
            {
                return rest;
            }
        }
    }
    let (_, base) = split_virtual_path(filename);
    if base.is_empty() { filename } else { base }
}

fn put_file_entry(buf: &mut BytesMut, f: &SharedFileEntry, dir_name: Option<&str>) {
    buf.put_u8(1); // file entry code, always 1 (0 rejects the whole message)
    let name = match dir_name {
        Some(dir) => wire_basename(dir, &f.filename),
        None => f.filename.as_str(),
    };
    put_string(buf, name);
    buf.put_u64_le(f.size);
    put_string(buf, &f.ext);
    buf.put_u32_le(u32::try_from(f.attrs.len()).unwrap_or(u32::MAX));
    for attr in &f.attrs {
        buf.put_u32_le(attr.code);
        buf.put_u32_le(attr.value);
    }
}

fn get_file_entry(buf: &mut &[u8], dir_name: Option<&str>) -> CoreResult<SharedFileEntry> {
    let code = get_u8_checked(buf, "file entry code")?;
    if code == 0 {
        return Err(CoreError::Network(
            "peer rejected file entry (code 0)".to_string(),
        ));
    }
    let name = get_string(buf)?;
    let size = get_u64_checked(buf, "file size")?;
    let ext = get_string(buf)?;
    let attr_count = get_u32_checked(buf, "attr count")? as usize;
    check_collection_count(attr_count, "file attrs")?;
    let mut attrs = Vec::with_capacity(attr_count);
    for _ in 0..attr_count {
        let code = get_u32_checked(buf, "attr code")?;
        let value = get_u32_checked(buf, "attr value")?;
        attrs.push(SharedFileAttr { code, value });
    }
    let filename = match dir_name {
        Some(dir) => join_virtual_path(dir, &name),
        None => name,
    };
    Ok(SharedFileEntry {
        filename,
        size,
        ext,
        attrs,
    })
}

fn put_file_list(buf: &mut BytesMut, files: &[SharedFileEntry], dir_name: Option<&str>) {
    buf.put_u32_le(u32::try_from(files.len()).unwrap_or(u32::MAX));
    for f in files {
        put_file_entry(buf, f, dir_name);
    }
}

fn get_file_list(
    buf: &mut &[u8],
    ctx: &str,
    dir_name: Option<&str>,
) -> CoreResult<Vec<SharedFileEntry>> {
    let count = get_u32_checked(buf, ctx)? as usize;
    check_collection_count(count, ctx)?;
    let mut files = Vec::with_capacity(count);
    for _ in 0..count {
        files.push(get_file_entry(buf, dir_name)?);
    }
    Ok(files)
}

fn put_dirs(buf: &mut BytesMut, dirs: &[SharedDirEntry]) {
    buf.put_u32_le(u32::try_from(dirs.len()).unwrap_or(u32::MAX));
    for d in dirs {
        put_string(buf, &d.dir_name);
        put_file_list(buf, &d.files, Some(&d.dir_name));
    }
}

fn get_dirs(buf: &mut &[u8], ctx: &str) -> CoreResult<Vec<SharedDirEntry>> {
    let dir_count = get_u32_checked(buf, ctx)? as usize;
    check_collection_count(dir_count, ctx)?;
    let mut dirs = Vec::with_capacity(dir_count);
    for _ in 0..dir_count {
        let dir_name = get_string(buf)?;
        let files = get_file_list(buf, ctx, Some(&dir_name))?;
        dirs.push(SharedDirEntry { dir_name, files });
    }
    Ok(dirs)
}
#[allow(clippy::too_many_lines)]
pub fn encode_peer_message(msg: &PeerMessage) -> CoreResult<Vec<u8>> {
    let mut buf = BytesMut::with_capacity(64);
    match msg {
        PeerMessage::SharesRequest => buf.put_u32_le(CODE_SHARES_REQUEST),
        PeerMessage::SharesResponse { dirs, private_dirs } => {
            buf.put_u32_le(CODE_SHARES_RESPONSE);
            let mut raw = BytesMut::with_capacity(256);
            put_dirs(&mut raw, dirs);
            raw.put_u32_le(0); // unknown / obsolete
            put_dirs(&mut raw, private_dirs);
            let compressed = compress_zlib(&raw)?;
            buf.put_slice(&compressed);
        }
        PeerMessage::FileSearchResponse {
            username,
            token,
            files,
            free_slots,
            avg_speed,
            queue_length,
            locked_files,
        } => {
            buf.put_u32_le(CODE_FILE_SEARCH_RESPONSE);
            let mut raw = BytesMut::with_capacity(256);
            put_string(&mut raw, username);
            raw.put_u32_le(*token);
            put_file_list(&mut raw, files, None);
            raw.put_u8(u8::from(*free_slots));
            raw.put_u32_le(*avg_speed);
            raw.put_u32_le(*queue_length);
            raw.put_u32_le(0); // unknown / obsolete
            put_file_list(&mut raw, locked_files, None);
            let compressed = compress_zlib(&raw)?;
            buf.put_slice(&compressed);
        }
        PeerMessage::UserInfoRequest => buf.put_u32_le(CODE_USER_INFO_REQUEST),
        PeerMessage::UserInfoResponse {
            description,
            has_picture,
            total_uploads,
            queue_size,
            has_free_slots,
        } => {
            buf.put_u32_le(CODE_USER_INFO_RESPONSE);
            put_string(&mut buf, description);
            buf.put_u8(u8::from(*has_picture));
            if *has_picture {
                put_string(&mut buf, ""); // picture bytes (empty: we never send one)
            }
            buf.put_u32_le(*total_uploads);
            buf.put_u32_le(*queue_size);
            buf.put_u8(u8::from(*has_free_slots));
            buf.put_u32_le(0); // upload permission: everyone
        }
        PeerMessage::TransferRequest {
            direction,
            token,
            filename,
            size,
        } => {
            buf.put_u32_le(CODE_TRANSFER_REQUEST);
            buf.put_u32_le(*direction);
            buf.put_u32_le(*token);
            put_string(&mut buf, filename);
            if *direction == TRANSFER_DIRECTION_UPLOAD {
                buf.put_u64_le(*size);
            }
        }
        PeerMessage::TransferResponse {
            token,
            allowed,
            size,
            reason,
        } => {
            buf.put_u32_le(CODE_TRANSFER_RESPONSE);
            buf.put_u32_le(*token);
            buf.put_u8(u8::from(*allowed));
            if *allowed {
                if let Some(size) = size {
                    buf.put_u64_le(*size);
                }
            } else {
                put_string(&mut buf, reason.as_deref().unwrap_or("Cancelled"));
            }
        }
        PeerMessage::QueueUpload { filename } => {
            buf.put_u32_le(CODE_QUEUE_UPLOAD);
            put_string(&mut buf, filename);
        }
        PeerMessage::PlaceInQueueResponse { filename, place } => {
            buf.put_u32_le(CODE_PLACE_IN_QUEUE_RESPONSE);
            put_string(&mut buf, filename);
            buf.put_u32_le(*place);
        }
        PeerMessage::UploadFailed { filename } => {
            buf.put_u32_le(CODE_UPLOAD_FAILED);
            put_string(&mut buf, filename);
        }
        PeerMessage::UploadDenied { filename, reason } => {
            buf.put_u32_le(CODE_UPLOAD_DENIED);
            put_string(&mut buf, filename);
            put_string(&mut buf, reason);
        }
        PeerMessage::PlaceInQueueRequest { filename } => {
            buf.put_u32_le(CODE_PLACE_IN_QUEUE_REQUEST);
            put_string(&mut buf, filename);
        }
        PeerMessage::Unknown { code, payload } => {
            buf.put_u32_le(*code);
            buf.put_slice(payload);
        }
    }
    Ok(buf.to_vec())
}
#[allow(clippy::too_many_lines)]
pub fn decode_peer_message(mut payload: &[u8]) -> CoreResult<PeerMessage> {
    if payload.remaining() < 4 {
        return Err(CoreError::Network("empty peer frame".to_string()));
    }
    let code = payload.get_u32_le();
    match code {
        CODE_SHARES_REQUEST => Ok(PeerMessage::SharesRequest),
        CODE_SHARES_RESPONSE => {
            let raw_bytes = decompress_zlib_bounded(payload, MAX_DECOMPRESSED_SIZE)?;
            let mut raw = raw_bytes.as_slice();
            let dirs = get_dirs(&mut raw, "SharesResponse dirs")?;
            // Optional trailing fields: unknown u32 + private folders.
            if raw.remaining() >= 4 {
                let _unknown = get_u32_checked(&mut raw, "SharesResponse unknown")?;
            }
            let private_dirs = if raw.remaining() >= 4 {
                get_dirs(&mut raw, "SharesResponse private dirs")?
            } else {
                Vec::new()
            };
            Ok(PeerMessage::SharesResponse { dirs, private_dirs })
        }
        CODE_FILE_SEARCH_RESPONSE => {
            let raw_bytes = decompress_zlib_bounded(payload, MAX_DECOMPRESSED_SIZE)?;
            let mut raw = raw_bytes.as_slice();
            let username = get_string(&mut raw)?;
            let token = get_u32_checked(&mut raw, "FileSearchResponse token")?;
            let files = get_file_list(&mut raw, "FileSearchResponse files", None)?;
            let free_slots = get_u8_checked(&mut raw, "FileSearchResponse free_slots")? != 0;
            let avg_speed = get_u32_checked(&mut raw, "FileSearchResponse avg_speed")?;
            let queue_length = get_u32_checked(&mut raw, "FileSearchResponse queue_length")?;
            if raw.remaining() >= 4 {
                let _unknown = get_u32_checked(&mut raw, "FileSearchResponse unknown")?;
            }
            let locked_files = if raw.remaining() >= 4 {
                get_file_list(&mut raw, "FileSearchResponse locked_files", None)?
            } else {
                Vec::new()
            };
            Ok(PeerMessage::FileSearchResponse {
                username,
                token,
                files,
                free_slots,
                avg_speed,
                queue_length,
                locked_files,
            })
        }
        CODE_USER_INFO_REQUEST => Ok(PeerMessage::UserInfoRequest),
        CODE_USER_INFO_RESPONSE => {
            let description = get_string(&mut payload)?;
            let has_picture = get_u8_checked(&mut payload, "UserInfo has_picture")? != 0;
            if has_picture {
                let _picture = get_bytes(&mut payload, "UserInfo picture")?;
            }
            let total_uploads = get_u32_checked(&mut payload, "UserInfo upload_slots")?;
            let queue_size = get_u32_checked(&mut payload, "UserInfo queue_size")?;
            let has_free_slots = get_u8_checked(&mut payload, "UserInfo has_free_slots")? != 0;
            Ok(PeerMessage::UserInfoResponse {
                description,
                has_picture,
                total_uploads,
                queue_size,
                has_free_slots,
            })
        }
        CODE_TRANSFER_REQUEST => {
            let direction = get_u32_checked(&mut payload, "TransferRequest direction")?;
            let token = get_u32_checked(&mut payload, "TransferRequest token")?;
            let filename = get_string(&mut payload)?;
            let size = if direction == TRANSFER_DIRECTION_UPLOAD && payload.remaining() >= 8 {
                payload.get_u64_le()
            } else {
                0
            };
            Ok(PeerMessage::TransferRequest {
                direction,
                token,
                filename,
                size,
            })
        }
        CODE_TRANSFER_RESPONSE => {
            let token = get_u32_checked(&mut payload, "TransferResponse token")?;
            let allowed = get_u8_checked(&mut payload, "TransferResponse allowed")? != 0;
            if allowed {
                // Legacy download responses include the file size; upload responses do not.
                let size = if payload.remaining() >= 8 {
                    Some(payload.get_u64_le())
                } else {
                    None
                };
                Ok(PeerMessage::TransferResponse {
                    token,
                    allowed,
                    size,
                    reason: None,
                })
            } else {
                let reason = get_string(&mut payload).ok();
                Ok(PeerMessage::TransferResponse {
                    token,
                    allowed,
                    size: None,
                    reason,
                })
            }
        }
        CODE_QUEUE_UPLOAD => Ok(PeerMessage::QueueUpload {
            filename: get_string(&mut payload)?,
        }),
        CODE_PLACE_IN_QUEUE_RESPONSE => {
            let filename = get_string(&mut payload)?;
            let place = get_u32_checked(&mut payload, "PlaceInQueueResponse place")?;
            Ok(PeerMessage::PlaceInQueueResponse { filename, place })
        }
        CODE_UPLOAD_FAILED => Ok(PeerMessage::UploadFailed {
            filename: get_string(&mut payload)?,
        }),
        CODE_UPLOAD_DENIED => {
            let filename = get_string(&mut payload)?;
            let reason = get_string(&mut payload)?;
            Ok(PeerMessage::UploadDenied { filename, reason })
        }
        CODE_PLACE_IN_QUEUE_REQUEST => Ok(PeerMessage::PlaceInQueueRequest {
            filename: get_string(&mut payload)?,
        }),
        other => Ok(PeerMessage::Unknown {
            code: other,
            payload: payload.to_vec(),
        }),
    }
}
