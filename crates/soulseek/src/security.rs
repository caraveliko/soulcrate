use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use soulcrate_core::{CoreError, CoreResult};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Hard ceiling (32 MiB) for decompressed Soulseek payloads (`SharesResponse`, `FileSearchResponse`).
pub const MAX_DECOMPRESSED_SIZE: usize = 32 * 1024 * 1024;

/// Compresses `data` using standard zlib framing.
pub fn compress_zlib(data: &[u8]) -> CoreResult<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .map_err(|e| CoreError::Network(format!("zlib compress failed: {e}")))?;
    encoder
        .finish()
        .map_err(|e| CoreError::Network(format!("zlib finish failed: {e}")))
}

/// Decompresses a zlib-framed payload with a strict upper bound (`max_bytes`) to prevent zip-bombs.
pub fn decompress_zlib_bounded(data: &[u8], max_bytes: usize) -> CoreResult<Vec<u8>> {
    let limit = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let decoder = ZlibDecoder::new(data);
    let mut limited = decoder.take(limit);
    let mut out = Vec::new();
    limited
        .read_to_end(&mut out)
        .map_err(|e| CoreError::Network(format!("zlib decompress failed: {e}")))?;

    if out.len() > max_bytes {
        return Err(CoreError::PolicyViolation(format!(
            "decompressed zlib payload exceeds max allowed {max_bytes} bytes"
        )));
    }
    Ok(out)
}

fn sanitize_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    cleaned.trim().trim_end_matches('.').to_string()
}

/// Sanitizes a remote Soulseek path (typically Windows-style `@@share\Artist\Album\track.flac`)
/// and resolves it safely underneath `base_dir`, rejecting traversal (`..`), NUL bytes,
/// absolute POSIX paths, and Windows drive-letter prefixes.
pub fn sanitize_remote_path(remote_path: &str, base_dir: &Path) -> CoreResult<PathBuf> {
    if remote_path.trim().is_empty() {
        return Err(CoreError::PolicyViolation(
            "remote path cannot be empty".to_string(),
        ));
    }
    if remote_path.contains('\0') {
        return Err(CoreError::PolicyViolation(
            "remote path contains NUL byte".to_string(),
        ));
    }

    let normalized = remote_path.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(CoreError::PolicyViolation(
            "absolute POSIX remote path rejected".to_string(),
        ));
    }

    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(CoreError::PolicyViolation(
            "Windows drive-letter remote path rejected".to_string(),
        ));
    }

    let mut dst = base_dir.to_path_buf();
    let mut pushed = 0usize;

    for (idx, raw_seg) in normalized.split('/').enumerate() {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." {
            return Err(CoreError::PolicyViolation(
                "path traversal rejected".to_string(),
            ));
        }
        if idx == 0 && seg.starts_with("@@") {
            continue;
        }
        let safe = sanitize_segment(seg);
        if safe.is_empty() || safe == "." || safe == ".." {
            return Err(CoreError::PolicyViolation(
                "unsafe path segment rejected".to_string(),
            ));
        }
        dst.push(safe);
        pushed += 1;
    }

    if pushed == 0 {
        return Err(CoreError::PolicyViolation(
            "remote path yielded no valid components".to_string(),
        ));
    }

    Ok(dst)
}
