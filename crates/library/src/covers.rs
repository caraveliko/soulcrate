use soulcrate_core::{CoreError, CoreResult};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use uuid::Uuid;

/// On-disk cache of album cover thumbnails.
///
/// Thumbnails are generated once with `FFmpeg` (already required by the converter
/// crate) and stored as `<cache_dir>/<source_hash>-<size>.jpg`. Generation is
/// atomic: a unique temporary file is encoded first and renamed into place.
#[derive(Debug, Clone)]
pub struct CoverCache {
    dir: PathBuf,
}

impl CoverCache {
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Stable content hash used to key cached derivatives.
    #[must_use]
    pub fn hash_bytes(bytes: &[u8]) -> String {
        format!("{:016x}", xxhash_rust::xxh3::xxh3_64(bytes))
    }

    /// Returns JPEG bytes of the source image scaled to fit within `size` x `size`
    /// (preserving aspect ratio, never upscaling). `size` is clamped to 64..=1024.
    pub async fn thumbnail(
        &self,
        source_hash: &str,
        source_bytes: &[u8],
        mime: &str,
        size: u32,
    ) -> CoreResult<Vec<u8>> {
        let size = size.clamp(64, 1024);
        tokio::fs::create_dir_all(&self.dir).await?;

        let target = self.dir.join(format!("{source_hash}-{size}.jpg"));
        if let Ok(cached) = tokio::fs::read(&target).await {
            return Ok(cached);
        }

        let ext = match mime.to_ascii_lowercase().as_str() {
            "image/png" => "png",
            "image/webp" => "webp",
            _ => "jpg",
        };
        let token = Uuid::new_v4();
        let src = self.dir.join(format!(".{source_hash}-{token}.{ext}"));
        let tmp_out = self.dir.join(format!(".{source_hash}-{size}-{token}.jpg"));
        tokio::fs::write(&src, source_bytes).await?;

        let scale =
            format!("scale='min(iw,{size})':'min(ih,{size})':force_original_aspect_ratio=decrease");
        let output = tokio::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(&src)
            .args(["-frames:v", "1", "-update", "1", "-vf", &scale, "-q:v", "4"])
            .arg(&tmp_out)
            .stdin(Stdio::null())
            .output();

        let result = tokio::time::timeout(Duration::from_secs(15), output).await;
        let _ = tokio::fs::remove_file(&src).await;

        match result {
            Ok(Ok(out)) if out.status.success() => {
                let bytes = tokio::fs::read(&tmp_out).await?;
                tokio::fs::rename(&tmp_out, &target).await?;
                Ok(bytes)
            }
            Ok(Ok(out)) => {
                let _ = tokio::fs::remove_file(&tmp_out).await;
                let stderr = String::from_utf8_lossy(&out.stderr);
                Err(CoreError::Conversion(format!(
                    "ffmpeg failed generating cover thumbnail: {}",
                    stderr.trim()
                )))
            }
            Ok(Err(e)) => {
                let _ = tokio::fs::remove_file(&tmp_out).await;
                Err(CoreError::Io(e))
            }
            Err(_) => {
                let _ = tokio::fs::remove_file(&tmp_out).await;
                Err(CoreError::Internal(
                    "cover thumbnail generation timed out".to_string(),
                ))
            }
        }
    }
}
