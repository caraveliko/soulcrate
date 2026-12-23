import type {
  AuditIssueFilter,
  AuditRun,
  BatchTagApplyReport,
  BatchTagPreview,
  IssueStatus,
  TagIssue,
} from "../types";
import { isTauri, tauriInvoke } from "./transport";

// Salud de tags es solo-desktop (dirección desktop-only aprobada):
// no hay endpoints de audit en el daemon.
function requireTauri(): void {
  if (!isTauri()) {
    throw new Error("La salud de tags solo está disponible en la app de escritorio");
  }
}

export async function runInstantAudit(): Promise<AuditRun> {
  requireTauri();
  return tauriInvoke<AuditRun>("audit_run_instant");
}

export async function runDeepAudit(
  rootPath?: string,
  batchSize?: number,
): Promise<AuditRun> {
  requireTauri();
  return tauriInvoke<AuditRun>("audit_run_deep", { rootPath, batchSize });
}

export async function pauseDeepAudit(): Promise<boolean> {
  requireTauri();
  return tauriInvoke<boolean>("audit_pause_deep");
}

export async function listTagIssues(filter: AuditIssueFilter): Promise<TagIssue[]> {
  requireTauri();
  return tauriInvoke<TagIssue[]>("audit_list_issues", { filter });
}

export async function setTagIssueStatus(
  id: string,
  status: IssueStatus,
  reason?: string,
): Promise<void> {
  requireTauri();
  return tauriInvoke<void>("audit_set_issue_status", { id, status, reason });
}

export async function proposeTagFix(issueIds: string[]): Promise<string> {
  requireTauri();
  return tauriInvoke<string>("audit_propose_fix", { issueIds });
}

export async function previewTagFix(proposalId: string): Promise<BatchTagPreview> {
  requireTauri();
  return tauriInvoke<BatchTagPreview>("audit_preview_fix", { proposalId });
}

export async function applyTagFix(proposalId: string): Promise<BatchTagApplyReport> {
  requireTauri();
  return tauriInvoke<BatchTagApplyReport>("audit_apply_fix", { proposalId });
}
