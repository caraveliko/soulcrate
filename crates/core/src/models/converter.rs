use super::library::AudioFormat;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LossyToLosslessPolicy {
    Block,
    Warn,
    Allow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct ConversionProfile {
    pub name: String,
    pub target_format: AudioFormat,
    pub bitrate_kbps: Option<u32>,
    pub quality: Option<u8>,
    pub preserve_sample_rate: bool,
    pub preserve_bit_depth: bool,
    pub preserve_metadata: bool,
    pub preserve_cover_art: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversionJob {
    pub job_id: Uuid,
    pub input_files: Vec<PathBuf>,
    pub output_dir: PathBuf,
    pub profile: ConversionProfile,
    pub lossy_to_lossless_policy: LossyToLosslessPolicy,
    pub max_concurrency: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversionReport {
    pub job_id: Uuid,
    pub output_files: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityReport {
    pub path: PathBuf,
    pub is_valid: bool,
    pub details: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CueTrack {
    pub track_number: u32,
    pub title: Option<String>,
    pub performer: Option<String>,
    pub start_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CueSheet {
    pub performer: Option<String>,
    pub title: Option<String>,
    pub file_name: String,
    pub tracks: Vec<CueTrack>,
}
