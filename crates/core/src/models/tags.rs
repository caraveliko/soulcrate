use super::library::AudioFileMetadata;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackTagRecord {
    pub file_path: PathBuf,
    pub file_name: String,
    pub metadata: AudioFileMetadata,
    pub extended_tags: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TagFieldSummary {
    Empty,
    Same { value: String },
    Varies,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchTagInspection {
    pub files: Vec<TrackTagRecord>,
    pub common_fields: BTreeMap<String, TagFieldSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchTagPatch {
    pub file_paths: Vec<PathBuf>,
    #[serde(default)]
    pub set_fields: BTreeMap<String, String>,
    #[serde(default)]
    pub remove_fields: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchTagApplyReport {
    /// Id del plan de mutación aplicado (enlace a la Bitácora).
    pub plan_id: Uuid,
    pub updated_files: usize,
    pub reindexed_dirs: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConvertMode {
    TagToFilename,
    FilenameToTag,
    TagToTag,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertRequest {
    pub mode: ConvertMode,
    pub file_paths: Vec<PathBuf>,
    pub pattern: String,
    pub target_field: Option<String>,
    pub base_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertPreviewItem {
    pub file_path: PathBuf,
    pub matched: bool,
    pub new_path: Option<PathBuf>,
    pub set_fields: BTreeMap<String, String>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertPreviewResponse {
    pub plan_id: Uuid,
    pub mode: ConvertMode,
    pub items: Vec<ConvertPreviewItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertApplyReport {
    pub applied_files: usize,
    pub skipped_files: usize,
    pub reindexed_dirs: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseMode {
    Upper,
    Lower,
    Title,
    TitlePreserveUpper,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TagAction {
    CaseConversion {
        field: String,
        mode: CaseMode,
    },
    Replace {
        field: String,
        from: String,
        to: String,
        case_sensitive: bool,
    },
    RegexReplace {
        field: String,
        pattern: String,
        replacement: String,
    },
    FormatValue {
        field: String,
        format_string: String,
    },
    RemoveFields {
        fields: Vec<String>,
    },
    RemoveFieldsExcept {
        keep_fields: Vec<String>,
    },
    AutoNumber {
        start_track: u32,
        pad_width: usize,
        save_total_tracks: bool,
        reset_per_dir: bool,
        disc_number: Option<u32>,
        total_discs: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRunRequest {
    pub file_paths: Vec<PathBuf>,
    pub actions: Vec<TagAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionPreviewItem {
    pub file_path: PathBuf,
    pub set_fields: BTreeMap<String, String>,
    pub remove_fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionPreviewResponse {
    pub plan_id: Uuid,
    pub items: Vec<ActionPreviewItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionApplyReport {
    pub applied_files: usize,
    pub reindexed_dirs: usize,
    pub undo_batch_id: Option<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoReport {
    pub restored_files: usize,
    pub reindexed_dirs: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverArtInfo {
    pub mime_type: String,
    pub pic_type: String,
    pub size_bytes: usize,
    pub data_base64: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverArtOpReport {
    pub updated_files: usize,
    pub exported_paths: Vec<PathBuf>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDiff {
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchTagPreviewItem {
    pub file_path: String,
    pub changes: Vec<TagDiff>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchTagPreview {
    pub plan_id: Uuid,
    pub file_count: i64,
    pub items: Vec<BatchTagPreviewItem>,
}
