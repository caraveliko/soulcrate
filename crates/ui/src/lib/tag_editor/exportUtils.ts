import type { TagAction, TrackTagRecord } from "../types";

export type ExportFormat = "csv" | "json" | "html" | "txt" | "m3u8";

export interface ExportOptions {
  format: ExportFormat;
  pattern: string;
  writeBom: boolean;
  extendedM3u: boolean;
  relativePaths: boolean;
  baseDir?: string;
}

export interface ActionGroupPreset {
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  actions: TagAction[];
}

export const ACTION_GROUPS_KEY = "sc.actionGroups.v1";

export const DEFAULT_ACTION_GROUPS: ActionGroupPreset[] = [
  {
    id: "case_title",
    name: "Normalizar mayúsculas (Title Case)",
    description: "Convierte Título, Artista y Álbum a mayúsculas iniciales (estilo Case conversion.mta).",
    enabled: true,
    actions: [
      { type: "case_conversion", field: "TITLE", mode: "title" },
      { type: "case_conversion", field: "ARTIST", mode: "title" },
      { type: "case_conversion", field: "ALBUM", mode: "title" },
    ],
  },
  {
    id: "clean_web",
    name: "Limpiar %20 y guiones bajos",
    description: "Reemplaza codificación URL y guiones bajos por espacios en Título y Artista (estilo Standard.mta).",
    enabled: false,
    actions: [
      { type: "replace", field: "TITLE", from: "%20", to: " ", case_sensitive: false },
      { type: "replace", field: "TITLE", from: "_", to: " ", case_sensitive: false },
      { type: "replace", field: "ARTIST", from: "%20", to: " ", case_sensitive: false },
      { type: "replace", field: "ARTIST", from: "_", to: " ", case_sensitive: false },
    ],
  },
  {
    id: "standard_feat",
    name: "Estandarizar DJ / MC / feat",
    description: "Normaliza prefijos comunes en el campo Artista y Título.",
    enabled: false,
    actions: [
      { type: "replace", field: "ARTIST", from: "Dj ", to: "DJ ", case_sensitive: true },
      { type: "replace", field: "ARTIST", from: "Mc ", to: "MC ", case_sensitive: true },
      { type: "replace", field: "TITLE", from: "Feat.", to: "feat.", case_sensitive: true },
    ],
  },
];

export function loadActionGroups(): ActionGroupPreset[] {
  try {
    const raw = localStorage.getItem(ACTION_GROUPS_KEY);
    if (!raw) return DEFAULT_ACTION_GROUPS.map((g) => ({ ...g, actions: [...g.actions] }));
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed) || parsed.length === 0) {
      return DEFAULT_ACTION_GROUPS.map((g) => ({ ...g, actions: [...g.actions] }));
    }
    return parsed as ActionGroupPreset[];
  } catch {
    return DEFAULT_ACTION_GROUPS.map((g) => ({ ...g, actions: [...g.actions] }));
  }
}

export function saveActionGroups(groups: ActionGroupPreset[]): void {
  try {
    localStorage.setItem(ACTION_GROUPS_KEY, JSON.stringify(groups));
  } catch {
    // Ignore storage quota errors
  }
}

function csvEscape(v: string): string {
  if (/[",\r\n]/.test(v)) return `"${v.replace(/"/g, '""')}"`;
  return v;
}

function htmlEscape(v: string): string {
  return v
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function formatLine(rec: TrackTagRecord, pattern: string): string {
  const m = rec.metadata;
  const ext = rec.extended_tags;
  return pattern.replace(/%([a-zA-Z0-9_]+)%/g, (_, token: string) => {
    const k = token.toLowerCase();
    switch (k) {
      case "track":
      case "tracknumber":
        return m.track_number != null ? String(m.track_number).padStart(2, "0") : "";
      case "disc":
      case "discnumber":
        return m.disc_number != null ? String(m.disc_number) : "";
      case "title":
        return m.title ?? "";
      case "artist":
        return m.artist ?? "";
      case "albumartist":
        return m.album_artist ?? ext["ALBUMARTIST"]?.[0] ?? "";
      case "album":
        return m.album ?? "";
      case "year":
      case "date":
        return m.year != null ? String(m.year) : ext["DATE"]?.[0] ?? "";
      case "genre":
        return m.genre ?? "";
      case "style":
        return m.style ?? ext["STYLE"]?.[0] ?? "";
      case "label":
        return m.label ?? ext["LABEL"]?.[0] ?? "";
      case "_filename_ext":
      case "_filename":
        return rec.file_name;
      case "_path":
        return rec.file_path;
      case "_codec":
        return m.format ?? "";
      case "_bitrate":
        return m.bitrate_kbps != null ? `${m.bitrate_kbps}` : "";
      default:
        return (ext[token] ?? ext[token.toUpperCase()] ?? []).join("; ");
    }
  });
}

function relativeOrFull(path: string, baseDir?: string): string {
  if (!baseDir) return path;
  const normBase = baseDir.replace(/[\\/]+$/, "");
  if (path.startsWith(normBase + "/") || path.startsWith(normBase + "\\")) {
    return path.slice(normBase.length + 1);
  }
  return path;
}

export function renderExport(files: TrackTagRecord[], opts: ExportOptions): string {
  if (opts.format === "json") {
    return JSON.stringify(
      files.map((f) => ({
        file_name: f.file_name,
        file_path: f.file_path,
        metadata: f.metadata,
        extended_tags: f.extended_tags,
      })),
      null,
      2,
    );
  }

  if (opts.format === "csv") {
    const header = ["Pista", "Título", "Artista", "Álbum", "Año", "Género", "Sello", "Códec", "Archivo", "Ruta"];
    const rows = files.map((f) => [
      f.metadata.track_number != null ? String(f.metadata.track_number) : "",
      f.metadata.title ?? "",
      f.metadata.artist ?? "",
      f.metadata.album ?? "",
      f.metadata.year != null ? String(f.metadata.year) : "",
      f.metadata.genre ?? "",
      f.metadata.label ?? "",
      f.metadata.format ?? "",
      f.file_name,
      f.file_path,
    ]);
    return [header, ...rows].map((r) => r.map(csvEscape).join(",")).join("\n");
  }

  if (opts.format === "html") {
    const rows = files
      .map(
        (f) => `<tr>
  <td>${htmlEscape(f.metadata.track_number != null ? String(f.metadata.track_number) : "")}</td>
  <td>${htmlEscape(f.metadata.title ?? "")}</td>
  <td>${htmlEscape(f.metadata.artist ?? "")}</td>
  <td>${htmlEscape(f.metadata.album ?? "")}</td>
  <td>${htmlEscape(f.metadata.year != null ? String(f.metadata.year) : "")}</td>
  <td>${htmlEscape(f.metadata.genre ?? "")}</td>
  <td><code>${htmlEscape(f.file_name)}</code></td>
</tr>`,
      )
      .join("\n");
    return `<!doctype html>
<html lang="es">
<head>
<meta charset="utf-8" />
<title>SoulCrate — Exportación de etiquetas</title>
<style>
  body { font-family: system-ui, sans-serif; background: #14110d; color: #f1e9dc; padding: 2rem; }
  table { width: 100%; border-collapse: collapse; font-size: 14px; }
  th, td { padding: 8px 10px; border-bottom: 1px solid rgba(241,229,211,0.12); text-align: left; }
  th { color: #c9a06a; font-weight: 600; }
  code { opacity: 0.78; font-size: 12px; }
</style>
</head>
<body>
<h1>SoulCrate — Exportación (${files.length} archivos)</h1>
<table>
<thead><tr><th>#</th><th>Título</th><th>Artista</th><th>Álbum</th><th>Año</th><th>Género</th><th>Archivo</th></tr></thead>
<tbody>
${rows}
</tbody>
</table>
</body>
</html>`;
  }

  if (opts.format === "m3u8") {
    const lines: string[] = [];
    if (opts.extendedM3u) lines.push("#EXTM3U");
    for (const f of files) {
      if (opts.extendedM3u) {
        const secs = f.metadata.duration_ms != null ? Math.round(f.metadata.duration_ms / 1000) : -1;
        const label = `${f.metadata.artist ?? "Desconocido"} - ${f.metadata.title ?? f.file_name}`;
        lines.push(`#EXTINF:${secs},${label}`);
      }
      lines.push(opts.relativePaths ? relativeOrFull(f.file_path, opts.baseDir) : f.file_path);
    }
    return lines.join("\n");
  }

  // txt
  const pat = opts.pattern.trim() || "%track% - %artist% - %title% (%album%, %year%)";
  return files.map((f) => formatLine(f, pat)).join("\n");
}

export function downloadExport(filename: string, content: string, format: ExportFormat, writeBom: boolean): void {
  const mimes: Record<ExportFormat, string> = {
    csv: "text/csv;charset=utf-8",
    json: "application/json;charset=utf-8",
    html: "text/html;charset=utf-8",
    txt: "text/plain;charset=utf-8",
    m3u8: "audio/x-mpegurl;charset=utf-8",
  };
  const payload = writeBom && format !== "json" ? `\uFEFF${content}` : content;
  const blob = new Blob([payload], { type: mimes[format] });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}
