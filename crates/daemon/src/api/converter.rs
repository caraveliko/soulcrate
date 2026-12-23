use axum::extract::State;
use axum::response::Json;
use serde::Deserialize;
use soulcrate_converter::FfmpegConverter;

use soulcrate_core::{
    AudioConverter, AudioFormat, ConversionJob, ConversionProfile, ConversionReport,
    LossyToLosslessPolicy,
};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{ApiError, DaemonState};

#[derive(Debug, Deserialize)]
pub struct RunConversionRequest {
    pub input_files: Vec<PathBuf>,
    pub output_dir: PathBuf,
    pub target_format: AudioFormat,
    pub bitrate_kbps: Option<u32>,
    pub lossy_to_lossless_policy: LossyToLosslessPolicy,
}

pub(super) async fn run_conversion(
    State(state): State<DaemonState>,
    Json(req): Json<RunConversionRequest>,
) -> Result<Json<ConversionReport>, ApiError> {
    let conv = FfmpegConverter::new(state.bus.clone());
    let job = ConversionJob {
        job_id: Uuid::new_v4(),
        input_files: req.input_files,
        output_dir: req.output_dir,
        profile: ConversionProfile {
            name: "custom".to_string(),
            target_format: req.target_format,
            bitrate_kbps: req.bitrate_kbps,
            quality: None,
            preserve_sample_rate: true,
            preserve_bit_depth: true,
            preserve_metadata: true,
            preserve_cover_art: true,
        },
        lossy_to_lossless_policy: req.lossy_to_lossless_policy,
        max_concurrency: 4,
    };
    let report = conv.convert_batch(job, CancellationToken::new()).await?;
    Ok(Json(report))
}
