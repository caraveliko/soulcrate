//! Comandos Tauri del audit de salud de tags (lote F).
//! Delegan 1:1 en `TagAudit` (núcleo probado en lotes A–E).

use soulcrate_core::{
    AuditIssueFilter, AuditRun, BatchTagApplyReport, BatchTagPreview, IssueStatus, TagIssue,
};
use tauri::State;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::UiState;

#[tauri::command]
pub(crate) async fn audit_run_instant(state: State<'_, UiState>) -> Result<AuditRun, String> {
    state.audit.run_instant().await.map_err(|e| e.to_string())
}

/// Lanza el audit profundo y espera a que termine (o se pause).
/// El progreso llega al frontend por el evento `AuditProgress`; la pausa
/// se pide con `audit_pause_deep`, que cancela el token y hace que esta
/// invocación resuelva con el run parcial (cursor persistido en BD).
#[tauri::command]
pub(crate) async fn audit_run_deep(
    state: State<'_, UiState>,
    root_path: Option<String>,
    batch_size: Option<u32>,
) -> Result<AuditRun, String> {
    let cancel = CancellationToken::new();
    {
        let mut guard = state.deep_cancel.lock().await;
        if guard.is_some() {
            return Err("ya hay un audit profundo en curso".to_string());
        }
        *guard = Some(cancel.clone());
    }
    let result = state
        .audit
        .run_deep(root_path.as_deref(), None, cancel, batch_size.unwrap_or(64))
        .await;
    *state.deep_cancel.lock().await = None;
    result.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn audit_pause_deep(state: State<'_, UiState>) -> Result<bool, String> {
    let guard = state.deep_cancel.lock().await;
    Ok(match guard.as_ref() {
        Some(cancel) => {
            cancel.cancel();
            true
        }
        None => false,
    })
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) async fn audit_list_issues(
    state: State<'_, UiState>,
    filter: AuditIssueFilter,
) -> Result<Vec<TagIssue>, String> {
    state
        .audit
        .list_issues(&filter)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) async fn audit_set_issue_status(
    state: State<'_, UiState>,
    id: Uuid,
    status: IssueStatus,
    reason: Option<String>,
) -> Result<(), String> {
    state
        .audit
        .set_issue_status(id, status, reason.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) async fn audit_propose_fix(
    state: State<'_, UiState>,
    issue_ids: Vec<Uuid>,
) -> Result<Uuid, String> {
    state
        .audit
        .propose_fix(&issue_ids)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn audit_preview_fix(
    state: State<'_, UiState>,
    proposal_id: Uuid,
) -> Result<BatchTagPreview, String> {
    state
        .audit
        .preview_fix(proposal_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn audit_apply_fix(
    state: State<'_, UiState>,
    proposal_id: Uuid,
) -> Result<BatchTagApplyReport, String> {
    state
        .audit
        .apply_fix(proposal_id)
        .await
        .map_err(|e| e.to_string())
}
