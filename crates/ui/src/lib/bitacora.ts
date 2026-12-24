/** Helpers puros de la Bitácora (spec 2026-12-24-trust-ui-design §3). */

export const PAGE_SIZE = 50;

const KIND_LABELS: Record<string, string> = {
  tag_patch: "Edición de tags",
  tag_convert: "Conversión de formato",
  tag_actions: "Acciones de tags",
  tag_health: "Corrección de salud de tags",
  cover_export: "Export de carátula",
  cover_import: "Import de carátula",
  cover_remove: "Eliminación de carátula",
  reorganize: "Reorganización",
  autotag_apply: "Auto-etiquetado Discogs",
};

const STATUS_LABELS: Record<string, string> = {
  preview: "Propuesto",
  applied: "Aplicado",
  failed: "Fallido",
  undone: "Deshecho",
  expired: "Expirado",
};

export const KIND_OPTIONS = Object.entries(KIND_LABELS).map(([value, label]) => ({
  value,
  label,
}));

export const STATUS_OPTIONS = Object.entries(STATUS_LABELS).map(([value, label]) => ({
  value,
  label,
}));

export function kindLabel(kind: string): string {
  return KIND_LABELS[kind] ?? kind;
}

export function statusLabel(status: string): string {
  return STATUS_LABELS[status] ?? status;
}

export function canUndoPlan(status: string): boolean {
  return status === "applied";
}

export type StatusTone = "ok" | "warn" | "bad" | "muted";

export function statusTone(status: string): StatusTone {
  switch (status) {
    case "applied":
      return "ok";
    case "preview":
      return "warn";
    case "failed":
      return "bad";
    default:
      return "muted";
  }
}
