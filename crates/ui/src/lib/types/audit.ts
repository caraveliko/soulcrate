export type AuditSeverity = "critical" | "warning" | "info";
export type IssueStatus = "open" | "ignored" | "resolved";
export type EntityKind = "track" | "album";
export type AuditMode = "instant" | "deep";

export interface TagIssue {
  id: string;
  fingerprint: string;
  rule_id: string;
  severity: AuditSeverity;
  entity_kind: EntityKind;
  entity_id: string;
  evidence_json: string;
  status: IssueStatus;
  ignore_reason: string | null;
  detected_at: string;
  resolved_at: string | null;
}

export interface AuditRun {
  id: string;
  mode: AuditMode;
  started_at: string;
  finished_at: string | null;
  cursor_json: string | null;
  files_read: number;
  errors_json: string;
  issues_found: number;
}

export interface AuditIssueFilter {
  severity: AuditSeverity | null;
  status: IssueStatus | null;
  album_id: string | null;
  limit: number;
  offset: number;
}

export interface AuditProgressPayload {
  run_id: string;
  processed: number;
  total: number;
  issues_found: number;
}
