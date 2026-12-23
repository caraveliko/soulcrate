pub mod api;
pub mod download_pipeline;
pub mod pipeline;

use std::path::PathBuf;

pub use api::{DaemonState, build_router};
pub use download_pipeline::DownloadPipelineService;
pub use pipeline::PipelineOrchestrator;

/// Resolves the directory used to cache generated cover thumbnails.
#[must_use]
pub fn default_cover_cache_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SOULCRATE_CACHE_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir).join("covers");
    }
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("soulcrate").join("covers");
    }
    PathBuf::from("./.soulcrate-cache/covers")
}

/// Resolves the directory used for mutation-plan backups and audit payloads.
#[must_use]
pub fn default_library_backup_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SOULCRATE_BACKUP_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("soulcrate").join("library_backups");
    }
    PathBuf::from("./.soulcrate-backups")
}
