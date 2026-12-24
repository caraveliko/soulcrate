use axum::extract::State;
use axum::response::Json;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use soulcrate_core::{CoreError, LibraryRepository};

use super::{ApiError, DaemonState};

const UI_SETTINGS_KEY: &str = "ui_settings_json";

#[derive(Debug, Serialize, Deserialize)]
pub struct UiSettingsEnvelope {
    pub settings: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct SaveUiSettingsRequest {
    pub settings: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldMappingPolicy {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagFilePolicies {
    pub leading_zeros_track: bool,
    pub leading_zeros_disc: bool,
    pub preserve_file_time: bool,
    pub folder_separator_replacement: String,
    pub default_cover_filename: String,
    pub hide_first_folder_image_as_cover: bool,
    pub file_filter_extensions: String,
    pub hide_standard_genres: bool,
    pub custom_genres: Vec<String>,
    pub field_mappings: Vec<FieldMappingPolicy>,
    pub id3_write_v2: bool,
    pub id3_write_v1: bool,
    pub id3_language: String,
    pub mp4_reuse_unmodified_atoms: bool,
}

impl Default for TagFilePolicies {
    fn default() -> Self {
        Self {
            leading_zeros_track: true,
            leading_zeros_disc: false,
            preserve_file_time: true,
            folder_separator_replacement: "-".to_string(),
            default_cover_filename: "cover.jpg".to_string(),
            hide_first_folder_image_as_cover: false,
            file_filter_extensions: "*.mp3;*.flac;*.m4a;*.ogg;*.opus;*.wav;*.aiff".to_string(),
            hide_standard_genres: false,
            custom_genres: Vec::new(),
            field_mappings: Vec::new(),
            id3_write_v2: true,
            id3_write_v1: false,
            id3_language: "spa".to_string(),
            mp4_reuse_unmodified_atoms: true,
        }
    }
}

pub fn extract_tag_file_policies(raw: Option<&Value>) -> TagFilePolicies {
    let mut out = TagFilePolicies::default();
    let Some(tf) = raw
        .and_then(|v| v.get("tagsAndFiles"))
        .and_then(Value::as_object)
    else {
        return out;
    };
    if let Some(v) = tf.get("leadingZerosTrack").and_then(Value::as_bool) {
        out.leading_zeros_track = v;
    }
    if let Some(v) = tf.get("leadingZerosDisc").and_then(Value::as_bool) {
        out.leading_zeros_disc = v;
    }
    if let Some(v) = tf.get("preserveFileTime").and_then(Value::as_bool) {
        out.preserve_file_time = v;
    }
    if let Some(v) = tf.get("folderSeparatorReplacement").and_then(Value::as_str) {
        out.folder_separator_replacement = v.to_string();
    }
    if let Some(v) = tf.get("defaultCoverFilename").and_then(Value::as_str) {
        out.default_cover_filename = v.to_string();
    }
    if let Some(v) = tf
        .get("hideFirstFolderImageAsCover")
        .and_then(Value::as_bool)
    {
        out.hide_first_folder_image_as_cover = v;
    }
    if let Some(v) = tf.get("fileFilterExtensions").and_then(Value::as_str) {
        out.file_filter_extensions = v.to_string();
    }
    if let Some(v) = tf.get("hideStandardGenres").and_then(Value::as_bool) {
        out.hide_standard_genres = v;
    }
    if let Some(arr) = tf.get("customGenres").and_then(Value::as_array) {
        out.custom_genres = arr
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect();
    }
    if let Some(arr) = tf.get("fieldMappings").and_then(Value::as_array) {
        out.field_mappings = arr
            .iter()
            .filter_map(|item| {
                let source = item.get("source")?.as_str()?.trim();
                let target = item.get("target")?.as_str()?.trim();
                if source.is_empty() || target.is_empty() {
                    return None;
                }
                Some(FieldMappingPolicy {
                    source: source.to_string(),
                    target: target.to_string(),
                })
            })
            .collect();
    }
    if let Some(v) = tf.get("id3WriteV2").and_then(Value::as_bool) {
        out.id3_write_v2 = v;
    }
    if let Some(v) = tf.get("id3WriteV1").and_then(Value::as_bool) {
        out.id3_write_v1 = v;
    }
    if let Some(v) = tf.get("id3Language").and_then(Value::as_str) {
        out.id3_language = v.to_string();
    }
    if let Some(v) = tf.get("mp4ReuseUnmodifiedAtoms").and_then(Value::as_bool) {
        out.mp4_reuse_unmodified_atoms = v;
    }
    out
}

pub(super) async fn get_ui_settings(
    State(state): State<DaemonState>,
) -> Result<Json<UiSettingsEnvelope>, ApiError> {
    let raw = state.db.get_app_setting(UI_SETTINGS_KEY).await?;
    let settings = match raw {
        Some(text) if !text.trim().is_empty() => serde_json::from_str::<Value>(&text)
            .map(Some)
            .unwrap_or(None),
        _ => None,
    };
    Ok(Json(UiSettingsEnvelope { settings }))
}

pub(super) async fn get_tag_file_policies(
    State(state): State<DaemonState>,
) -> Result<Json<TagFilePolicies>, ApiError> {
    let raw = state.db.get_app_setting(UI_SETTINGS_KEY).await?;
    let value = raw
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    Ok(Json(extract_tag_file_policies(value.as_ref())))
}

pub(super) async fn save_ui_settings(
    State(state): State<DaemonState>,
    Json(req): Json<SaveUiSettingsRequest>,
) -> Result<Json<UiSettingsEnvelope>, ApiError> {
    if !req.settings.is_object() {
        return Err(CoreError::InvalidInput("settings must be a JSON object".into()).into());
    }
    let text = serde_json::to_string(&req.settings)
        .map_err(|e| CoreError::InvalidInput(format!("invalid settings JSON: {e}")))?;
    state.db.set_app_setting(UI_SETTINGS_KEY, &text).await?;
    Ok(Json(UiSettingsEnvelope {
        settings: Some(req.settings),
    }))
}
