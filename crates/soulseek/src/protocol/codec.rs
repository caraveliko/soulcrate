use bytes::{Buf, BufMut, BytesMut};
use soulcrate_core::{CoreError, CoreResult};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Hard ceiling for a single length-prefixed Soulseek frame.
pub const MAX_FRAME_SIZE: usize = 16 * 1024 * 1024;
/// Hard ceiling for a single protocol string.
pub const MAX_STRING_LEN: usize = 1024 * 1024;
/// Hard ceiling for the number of entries in a protocol collection.
pub const MAX_COLLECTION_ITEMS: usize = 200_000;

pub(crate) fn put_string(buf: &mut BytesMut, s: &str) {
    let bytes = s.as_bytes();
    buf.put_u32_le(u32::try_from(bytes.len()).unwrap_or(u32::MAX));
    buf.put_slice(bytes);
}

pub(crate) fn get_string(buf: &mut &[u8]) -> CoreResult<String> {
    if buf.remaining() < 4 {
        return Err(CoreError::Network("truncated string length".to_string()));
    }
    let len = buf.get_u32_le() as usize;
    if len > MAX_STRING_LEN {
        return Err(CoreError::PolicyViolation(format!(
            "protocol string length {len} exceeds max {MAX_STRING_LEN}"
        )));
    }
    if buf.remaining() < len {
        return Err(CoreError::Network("truncated string payload".to_string()));
    }
    let slice = &buf[..len];
    buf.advance(len);
    String::from_utf8(slice.to_vec())
        .map_err(|e| CoreError::Network(format!("invalid utf-8 in protocol string: {e}")))
}

pub(crate) fn get_u8_checked(buf: &mut &[u8], ctx: &str) -> CoreResult<u8> {
    if buf.remaining() < 1 {
        return Err(CoreError::Network(format!("truncated u8 for {ctx}")));
    }
    Ok(buf.get_u8())
}

pub(crate) fn get_u32_checked(buf: &mut &[u8], ctx: &str) -> CoreResult<u32> {
    if buf.remaining() < 4 {
        return Err(CoreError::Network(format!("truncated u32 for {ctx}")));
    }
    Ok(buf.get_u32_le())
}

pub(crate) fn get_u64_checked(buf: &mut &[u8], ctx: &str) -> CoreResult<u64> {
    if buf.remaining() < 8 {
        return Err(CoreError::Network(format!("truncated u64 for {ctx}")));
    }
    Ok(buf.get_u64_le())
}

/// Encodes an IPv4 address (octets in network order, e.g. `[127, 0, 0, 1]`) using the
/// Soulseek wire representation: a little-endian `u32` holding the address in network
/// byte order (so the octets end up reversed on the wire).
pub(crate) fn put_ip(buf: &mut BytesMut, ip: [u8; 4]) {
    buf.put_u32_le(u32::from_be_bytes(ip));
}

/// Decodes an IPv4 address from the Soulseek wire representation into network-order
/// octets (e.g. `[127, 0, 0, 1]`).
pub(crate) fn get_ip(buf: &mut &[u8], ctx: &str) -> CoreResult<[u8; 4]> {
    let raw = get_u32_checked(buf, ctx)?;
    Ok(raw.to_be_bytes())
}

pub(crate) fn check_collection_count(count: usize, ctx: &str) -> CoreResult<()> {
    if count > MAX_COLLECTION_ITEMS {
        return Err(CoreError::PolicyViolation(format!(
            "{ctx} count {count} exceeds max {MAX_COLLECTION_ITEMS}"
        )));
    }
    Ok(())
}

/// Writes a length-prefixed (`u32 LE`) Soulseek frame.
pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, payload: &[u8]) -> CoreResult<()> {
    let len = u32::try_from(payload.len())
        .map_err(|_| CoreError::Network("frame exceeds u32 length".to_string()))?;
    if payload.len() > MAX_FRAME_SIZE {
        return Err(CoreError::Network(format!(
            "frame size {} exceeds max {MAX_FRAME_SIZE}",
            payload.len()
        )));
    }
    writer.write_all(&len.to_le_bytes()).await?;
    writer.write_all(payload).await?;
    writer.flush().await?;
    Ok(())
}

/// Reads a length-prefixed (`u32 LE`) Soulseek frame. Returns `Ok(None)` on clean EOF.
pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> CoreResult<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(CoreError::Io(e)),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_FRAME_SIZE {
        return Err(CoreError::Network(format!(
            "frame size {len} exceeds max {MAX_FRAME_SIZE}"
        )));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    Ok(Some(payload))
}

/// Cancel-safe incremental reader of length-prefixed (`u32 LE`) Soulseek frames.
///
/// Unlike [`read_frame`], the returned future may be dropped at any await point (for
/// example inside `tokio::select!` or `tokio::time::timeout`) without losing bytes: partial
/// data is kept in the internal buffer and resumed on the next call.
pub struct FrameReader<R> {
    inner: R,
    buffer: BytesMut,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            buffer: BytesMut::with_capacity(8 * 1024),
        }
    }

    /// Reads the next framed payload. Returns `Ok(None)` on clean EOF at a frame boundary.
    pub async fn next_frame(&mut self) -> CoreResult<Option<Vec<u8>>> {
        loop {
            if self.buffer.len() >= 4 {
                let len = u32::from_le_bytes([
                    self.buffer[0],
                    self.buffer[1],
                    self.buffer[2],
                    self.buffer[3],
                ]) as usize;
                if len > MAX_FRAME_SIZE {
                    return Err(CoreError::Network(format!(
                        "frame size {len} exceeds max {MAX_FRAME_SIZE}"
                    )));
                }
                if self.buffer.len() >= 4 + len {
                    self.buffer.advance(4);
                    let payload = self.buffer.split_to(len).to_vec();
                    return Ok(Some(payload));
                }
            }
            let mut chunk = [0u8; 8 * 1024];
            let read = self.inner.read(&mut chunk).await?;
            if read == 0 {
                if self.buffer.is_empty() {
                    return Ok(None);
                }
                return Err(CoreError::Network(
                    "truncated frame at end of stream".to_string(),
                ));
            }
            self.buffer.extend_from_slice(&chunk[..read]);
        }
    }
}

/// Reads a raw `u32` (little-endian, no length prefix) from an unframed stream.
pub async fn read_raw_u32<R: AsyncRead + Unpin>(reader: &mut R) -> CoreResult<u32> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf).await?;
    Ok(u32::from_le_bytes(buf))
}

/// Writes a raw `u32` (little-endian, no length prefix) to an unframed stream.
pub async fn write_raw_u32<W: AsyncWrite + Unpin>(writer: &mut W, value: u32) -> CoreResult<()> {
    writer.write_all(&value.to_le_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

/// Reads a raw `u64` (little-endian, no length prefix) from an unframed stream.
pub async fn read_raw_u64<R: AsyncRead + Unpin>(reader: &mut R) -> CoreResult<u64> {
    let mut buf = [0u8; 8];
    reader.read_exact(&mut buf).await?;
    Ok(u64::from_le_bytes(buf))
}

/// Writes a raw `u64` (little-endian, no length prefix) to an unframed stream.
pub async fn write_raw_u64<W: AsyncWrite + Unpin>(writer: &mut W, value: u64) -> CoreResult<()> {
    writer.write_all(&value.to_le_bytes()).await?;
    writer.flush().await?;
    Ok(())
}
