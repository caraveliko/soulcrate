use soulcrate_core::{CoreError, CoreResult, IntegrityReport};
use std::path::Path;
use tokio::process::Command;

/// Verifies FLAC bitstream integrity using `flac -t --silent`.
pub async fn verify_flac_file(path: &Path) -> CoreResult<IntegrityReport> {
    let output = Command::new("flac")
        .arg("-t")
        .arg("--silent")
        .arg(path)
        .output()
        .await
        .map_err(|e| CoreError::Conversion(format!("failed to invoke flac binary: {e}")))?;

    let is_valid = output.status.success();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let details = if stderr.is_empty() {
        None
    } else {
        Some(stderr)
    };

    Ok(IntegrityReport {
        path: path.to_path_buf(),
        is_valid,
        details,
    })
}
