import type { AuditSeverity, IssueStatus, TagIssue } from "../types";

export const RULE_LABELS: Record<string, string> = {
  R01: "Identidad o placeholder sospechoso",
  R02: "Año ausente o inválido",
  R03: "Carátula ausente",
  R04: "Numeración de pistas incompleta",
  R05: "Artista de álbum ausente",
  R06: "Álbum duplicado entre raíces",
  R07: "Duración desviada",
  R08: "Espacios basura",
  R09: "Texto sucio en fichero",
  R10: "Duplicado por clave normalizada",
};

export const SEVERITY_LABELS: Record<AuditSeverity, string> = {
  critical: "Crítica",
  warning: "Aviso",
  info: "Informativa",
};

export const STATUS_LABELS: Record<IssueStatus, string> = {
  open: "Abierta",
  ignored: "Ignorada",
  resolved: "Resuelta",
};

export function ruleLabel(ruleId: string): string {
  return RULE_LABELS[ruleId] ?? ruleId;
}

export function parseEvidence(issue: TagIssue): Record<string, unknown> {
  try {
    const parsed: unknown = JSON.parse(issue.evidence_json);
    if (parsed !== null && typeof parsed === "object" && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
    return {};
  } catch {
    return {};
  }
}

export function countBySeverity(issues: TagIssue[]): Record<AuditSeverity, number> {
  const counts: Record<AuditSeverity, number> = { critical: 0, warning: 0, info: 0 };
  for (const issue of issues) {
    counts[issue.severity] += 1;
  }
  return counts;
}

export interface IssueFilter {
  severity?: AuditSeverity;
  status?: IssueStatus;
  ruleId?: string;
}

export function filterIssues(issues: TagIssue[], filter: IssueFilter): TagIssue[] {
  return issues.filter(
    (issue) =>
      (filter.severity === undefined || issue.severity === filter.severity) &&
      (filter.status === undefined || issue.status === filter.status) &&
      (filter.ruleId === undefined || issue.rule_id === filter.ruleId),
  );
}

export function evidenceSummary(issue: TagIssue): string {
  const evidence = parseEvidence(issue);
  for (const key of ["summary", "title", "album", "file_path", "field"]) {
    const value = evidence[key];
    if (typeof value === "string" && value.length > 0) {
      return value;
    }
  }
  return issue.entity_id;
}
