use soulcrate_core::{CoreError, CoreResult, MovedFileReceipt};
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use xxhash_rust::xxh3::Xxh3;

const BUFFER_SIZE: usize = 64 * 1024;

/// Bytes sampled from the head and the tail of a file by [`compute_xxh3_sampled`].
const SAMPLE_BYTES: usize = 256 * 1024;
const SAMPLE_BYTES_U64: u64 = 256 * 1024;
const TAIL_OFFSET: i64 = -(256 * 1024);

/// Computes the streaming 64-bit `xxh3` hex digest of a file.
pub async fn compute_xxh3_file(path: &Path) -> CoreResult<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Xxh3::new();
    let mut buf = vec![0u8; BUFFER_SIZE];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:016x}", hasher.digest()))
}

/// Computes a fast fingerprint of a file: the `xxh3` digest of its length plus the first and
/// last 256 KiB (or the whole file when it is small).
///
/// Unlike [`compute_xxh3_file`] this never reads the full file, which makes library scans over
/// network mounts (NFS/SMB) orders of magnitude cheaper. It is meant for change/move detection
/// only; integrity verification must keep using [`compute_xxh3_file`].
pub async fn compute_xxh3_sampled(path: &Path) -> CoreResult<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let len = file.metadata().await?.len();
    let mut hasher = Xxh3::new();
    hasher.update(&len.to_le_bytes());
    if len <= SAMPLE_BYTES_U64 * 2 {
        let mut buf = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
        file.read_to_end(&mut buf).await?;
        hasher.update(&buf);
    } else {
        let mut buf = vec![0u8; SAMPLE_BYTES];
        file.read_exact(&mut buf).await?;
        hasher.update(&buf);
        file.seek(SeekFrom::End(TAIL_OFFSET)).await?;
        file.read_exact(&mut buf).await?;
        hasher.update(&buf);
    }
    Ok(format!("{:016x}", hasher.digest()))
}

/// Moves a file atomically on the same filesystem, falling back to
/// `copy_verify_and_swap` when `rename` fails across filesystems/partitions (`EXDEV`).
pub async fn atomic_move(src: &Path, dst: &Path) -> CoreResult<MovedFileReceipt> {
    if let Some(parent) = dst.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let bytes_written = tokio::fs::metadata(src).await?.len();

    match tokio::fs::rename(src, dst).await {
        Ok(()) => {
            let xxh3_hash = compute_xxh3_file(dst).await?;
            Ok(MovedFileReceipt {
                src: src.to_path_buf(),
                dst: dst.to_path_buf(),
                bytes_written,
                xxh3_hash,
                used_copy_fallback: false,
            })
        }
        Err(err) if is_cross_device(&err) => copy_verify_and_swap(src, dst).await,
        Err(err) => Err(CoreError::Io(err)),
    }
}

/// Cross-device safe move:
/// 1. Stream-copies `src` to `<dst>.soulcrate.tmp` while hashing.
/// 2. Flushes & `sync_all()` on the temporary file.
/// 3. Re-reads `<dst>.soulcrate.tmp` to verify `xxh3_64` matches `src`.
/// 4. Atomically renames `<dst>.soulcrate.tmp` -> `dst`.
/// 5. Deletes `src` only after verified rename.
pub async fn copy_verify_and_swap(src: &Path, dst: &Path) -> CoreResult<MovedFileReceipt> {
    if let Some(parent) = dst.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let tmp_path = temp_swap_path(dst);

    let mut src_file = tokio::fs::File::open(src).await?;
    let mut tmp_file = tokio::fs::File::create(&tmp_path).await?;
    let mut src_hasher = Xxh3::new();
    let mut buf = vec![0u8; BUFFER_SIZE];
    let mut bytes_written: u64 = 0;

    loop {
        let n = src_file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        src_hasher.update(&buf[..n]);
        tmp_file.write_all(&buf[..n]).await?;
        bytes_written += n as u64;
    }

    tmp_file.flush().await?;
    tmp_file.sync_all().await?;
    drop(tmp_file);
    drop(src_file);

    let expected_hash = format!("{:016x}", src_hasher.digest());
    let verified_hash = compute_xxh3_file(&tmp_path).await?;

    if expected_hash != verified_hash {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(CoreError::Integrity(format!(
            "xxh3 mismatch copying {} to {}: expected {expected_hash}, got {verified_hash}",
            src.display(),
            dst.display()
        )));
    }

    tokio::fs::rename(&tmp_path, dst).await?;
    tokio::fs::remove_file(src).await?;

    Ok(MovedFileReceipt {
        src: src.to_path_buf(),
        dst: dst.to_path_buf(),
        bytes_written,
        xxh3_hash: verified_hash,
        used_copy_fallback: true,
    })
}

fn temp_swap_path(dst: &Path) -> PathBuf {
    let mut os = dst.as_os_str().to_os_string();
    os.push(".soulcrate.tmp");
    PathBuf::from(os)
}

fn is_cross_device(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::CrossesDevices || err.raw_os_error() == Some(18) // EXDEV on Unix
}
