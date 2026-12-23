use soulcrate_converter::FfmpegConverter;
use soulcrate_core::{
    AudioConverter, AudioFormat, ConversionJob, ConversionProfile, ConversionReport,
    LossyToLosslessPolicy,
};
use std::path::PathBuf;
use tauri::State;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::UiState;

#[tauri::command]
pub(crate) async fn run_conversion(
    state: State<'_, UiState>,
    input_files: Vec<PathBuf>,
    output_dir: PathBuf,
    target_format: AudioFormat,
    bitrate_kbps: Option<u32>,
    lossy_to_lossless_policy: LossyToLosslessPolicy,
) -> Result<ConversionReport, String> {
    let conv = FfmpegConverter::new(state.bus.clone());
    let job = ConversionJob {
        job_id: Uuid::new_v4(),
        input_files,
        output_dir,
        profile: ConversionProfile {
            name: "custom".to_string(),
            target_format,
            bitrate_kbps,
            quality: None,
            preserve_sample_rate: true,
            preserve_bit_depth: true,
            preserve_metadata: true,
            preserve_cover_art: true,
        },
        lossy_to_lossless_policy,
        max_concurrency: 4,
    };
    conv.convert_batch(job, CancellationToken::new())
        .await
        .map_err(|e| e.to_string())
}
