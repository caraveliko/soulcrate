use serde_json::Value;
use soulcrate_core::LibraryRepository;
use tauri::State;

use crate::UiState;

const UI_SETTINGS_KEY: &str = "ui_settings_json";

#[tauri::command]
pub(crate) async fn get_ui_settings(state: State<'_, UiState>) -> Result<Option<Value>, String> {
    let raw = state
        .db
        .get_app_setting(UI_SETTINGS_KEY)
        .await
        .map_err(|e| e.to_string())?;
    let parsed = match raw {
        Some(text) if !text.trim().is_empty() => serde_json::from_str::<Value>(&text).ok(),
        _ => None,
    };
    Ok(parsed)
}

#[tauri::command]
pub(crate) async fn save_ui_settings(
    state: State<'_, UiState>,
    settings: Value,
) -> Result<Option<Value>, String> {
    if !settings.is_object() {
        return Err("settings must be a JSON object".to_string());
    }
    let text = serde_json::to_string(&settings).map_err(|e| e.to_string())?;
    state
        .db
        .set_app_setting(UI_SETTINGS_KEY, &text)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(settings))
}
