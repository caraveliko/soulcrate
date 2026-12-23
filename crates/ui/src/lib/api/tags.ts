import type {
  ActionApplyReport,
  ActionPreviewResponse,
  ActionRunRequest,
  BatchTagApplyReport,
  BatchTagInspection,
  BatchTagPatch,
  BatchTagPreview,
  ConvertApplyReport,
  ConvertPreviewResponse,
  ConvertRequest,
  CoverArtInfo,
  CoverArtOpReport,
  DiscogsApplyReport,
  DiscogsApplyRequest,
  DiscogsRelease,
  DiscogsSearchQuery,
  DiscogsSearchResult,
  MutationPlanCreated,
  UndoReport,
} from "../types";
import { DAEMON_HTTP, isTauri, tauriInvoke } from "./transport";

export async function openTagDirectory(
  dir: string,
  recursive = false,
): Promise<BatchTagInspection> {
  if (isTauri()) {
    return tauriInvoke<BatchTagInspection>("tags_open_dir", { dir, recursive });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/open-dir`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ dir, recursive }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<BatchTagInspection>;
}

export async function inspectTrackTags(filePaths: string[]): Promise<BatchTagInspection> {
  if (isTauri()) {
    return tauriInvoke<BatchTagInspection>("tags_inspect", { filePaths });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/inspect`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ file_paths: filePaths }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<BatchTagInspection>;
}

export async function previewTagPatch(patch: BatchTagPatch): Promise<BatchTagPreview> {
  if (isTauri()) {
    return tauriInvoke<BatchTagPreview>("tags_apply_preview", { patch });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/apply/preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(patch),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<BatchTagPreview>;
}

export async function applyTagPatch(planId: string): Promise<BatchTagApplyReport> {
  if (isTauri()) {
    return tauriInvoke<BatchTagApplyReport>("tags_apply", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/apply`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<BatchTagApplyReport>;
}

export async function previewTagConvert(req: ConvertRequest): Promise<ConvertPreviewResponse> {
  if (isTauri()) {
    return tauriInvoke<ConvertPreviewResponse>("tags_convert_preview", { req });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/convert/preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<ConvertPreviewResponse>;
}

export async function applyTagConvert(planId: string): Promise<ConvertApplyReport> {
  if (isTauri()) {
    return tauriInvoke<ConvertApplyReport>("tags_convert_apply", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/convert/apply`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<ConvertApplyReport>;
}

export async function previewTagActions(req: ActionRunRequest): Promise<ActionPreviewResponse> {
  if (isTauri()) {
    return tauriInvoke<ActionPreviewResponse>("tags_actions_preview", { req });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/actions/preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<ActionPreviewResponse>;
}

export async function applyTagActions(planId: string): Promise<ActionApplyReport> {
  if (isTauri()) {
    return tauriInvoke<ActionApplyReport>("tags_actions_apply", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/actions/apply`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<ActionApplyReport>;
}

export async function undoTagBatch(): Promise<UndoReport> {
  if (isTauri()) {
    return tauriInvoke<UndoReport>("tags_undo");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/undo`, { method: "POST" });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<UndoReport>;
}

export async function inspectCoverArt(filePath: string): Promise<CoverArtInfo | null> {
  if (isTauri()) {
    return tauriInvoke<CoverArtInfo | null>("tags_cover_inspect", { filePath });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/cover/inspect`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ file_path: filePath }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<CoverArtInfo | null>;
}

export async function previewCoverImport(
  filePaths: string[],
  imagePath: string,
): Promise<MutationPlanCreated> {
  if (isTauri()) {
    return tauriInvoke<MutationPlanCreated>("tags_cover_import_plan", { filePaths, imagePath });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/cover/import/preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ file_paths: filePaths, image_path: imagePath }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<MutationPlanCreated>;
}

export async function importCoverArt(planId: string): Promise<CoverArtOpReport> {
  if (isTauri()) {
    return tauriInvoke<CoverArtOpReport>("tags_cover_import", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/cover/import`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<CoverArtOpReport>;
}

export async function previewCoverExport(
  filePaths: string[],
  fileName = "Cover.jpg",
): Promise<MutationPlanCreated> {
  if (isTauri()) {
    return tauriInvoke<MutationPlanCreated>("tags_cover_export_plan", { filePaths, fileName });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/cover/export/preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ file_paths: filePaths, file_name: fileName }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<MutationPlanCreated>;
}

export async function exportCoverArt(planId: string): Promise<CoverArtOpReport> {
  if (isTauri()) {
    return tauriInvoke<CoverArtOpReport>("tags_cover_export", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/cover/export`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<CoverArtOpReport>;
}

export async function previewCoverRemove(filePaths: string[]): Promise<MutationPlanCreated> {
  if (isTauri()) {
    return tauriInvoke<MutationPlanCreated>("tags_cover_remove_plan", { filePaths });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/cover/remove/preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ file_paths: filePaths }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<MutationPlanCreated>;
}

export async function removeCoverArt(planId: string): Promise<CoverArtOpReport> {
  if (isTauri()) {
    return tauriInvoke<CoverArtOpReport>("tags_cover_remove", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/cover/remove`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<CoverArtOpReport>;
}

export async function searchDiscogsReleases(
  query: DiscogsSearchQuery,
): Promise<DiscogsSearchResult[]> {
  if (isTauri()) {
    return tauriInvoke<DiscogsSearchResult[]>("tags_discogs_search", { query });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/discogs/search`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(query),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<DiscogsSearchResult[]>;
}

export async function getDiscogsRelease(releaseId: number): Promise<DiscogsRelease> {
  if (isTauri()) {
    return tauriInvoke<DiscogsRelease>("tags_discogs_release", { releaseId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/discogs/release/${releaseId}`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<DiscogsRelease>;
}

export async function planDiscogsRelease(
  req: DiscogsApplyRequest,
): Promise<MutationPlanCreated> {
  if (isTauri()) {
    return tauriInvoke<MutationPlanCreated>("tags_discogs_plan", { req });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/discogs/plan`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<MutationPlanCreated>;
}

export async function applyDiscogsRelease(planId: string): Promise<DiscogsApplyReport> {
  if (isTauri()) {
    return tauriInvoke<DiscogsApplyReport>("tags_discogs_apply", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/tags/discogs/apply`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<DiscogsApplyReport>;
}
