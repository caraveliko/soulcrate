import type {
  Album,
  AlbumPage,
  AlbumQuery,
  AlbumWithTracks,
  ArtistPage,
  ArtistQuery,
  AutoTagApplyReport,
  AutoTagApplyRequest,
  AutoTagPreviewRequest,
  AutoTagPreviewResponse,
  BackupPruneReport,
  GenreCount,
  LibraryDashboard,
  LibraryFacets,
  LibraryHealthReport,
  LibraryRoot,
  LibrarySafetyState,
  LibraryWriteMode,
  MutationPlanCreated,
  MutationPlanDetail,
  MutationPlanFilter,
  MutationPlanPage,
  MutationPlanSummary,
  MutationUndoReport,
  ReorganizeApplyReport,
  ReorganizePreview,
  ReorganizeRequest,
  ReorganizeUndoReport,
  ReviewQueueItem,
  SearchHit,
  TrackPage,
  TrackQuery,
} from "../types";
import { DAEMON_HTTP, isTauri, tauriInvoke } from "./transport";

export async function searchLibrary(query: string, signal?: AbortSignal): Promise<SearchHit[]> {
  if (isTauri()) {
    return tauriInvoke<SearchHit[]>("search_library", { query });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/search?q=${encodeURIComponent(query)}`, {
    signal,
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<SearchHit[]>;
}

function buildQueryParams(query: Record<string, unknown>): URLSearchParams {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value === null || value === undefined || value === "") continue;
    params.set(key, String(value));
  }
  return params;
}

export async function listAlbumsPage(
  query: AlbumQuery = {},
  signal?: AbortSignal,
): Promise<AlbumPage> {
  if (isTauri()) {
    return tauriInvoke<AlbumPage>("list_albums", { query });
  }
  const params = buildQueryParams(query as Record<string, unknown>);
  const res = await fetch(`${DAEMON_HTTP}/api/library/albums?${params.toString()}`, { signal });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<AlbumPage>;
}

export async function listAlbums(genre?: string, artist?: string): Promise<Album[]> {
  const page = await listAlbumsPage({ genre, artist, limit: 500 });
  return page.items;
}

export async function listArtistsPage(
  query: ArtistQuery = {},
  signal?: AbortSignal,
): Promise<ArtistPage> {
  if (isTauri()) {
    return tauriInvoke<ArtistPage>("list_artists", { query });
  }
  const params = buildQueryParams(query as Record<string, unknown>);
  const res = await fetch(`${DAEMON_HTTP}/api/library/artists?${params.toString()}`, { signal });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<ArtistPage>;
}

export async function fetchAlbumCover(albumId: string, force = false): Promise<boolean> {
  if (isTauri()) {
    return tauriInvoke<boolean>("fetch_album_cover", { albumId, force });
  }
  return false;
}

export async function fetchArtistPhoto(artistName: string, force = false): Promise<boolean> {
  if (isTauri()) {
    return tauriInvoke<boolean>("fetch_artist_photo", { artistName, force });
  }
  return false;
}

export async function listTracksPage(
  query: TrackQuery = {},
  signal?: AbortSignal,
): Promise<TrackPage> {
  if (isTauri()) {
    return tauriInvoke<TrackPage>("list_tracks", { query });
  }
  const params = buildQueryParams(query as Record<string, unknown>);
  const res = await fetch(`${DAEMON_HTTP}/api/library/tracks?${params.toString()}`, { signal });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<TrackPage>;
}

export async function listFacets(): Promise<LibraryFacets> {
  if (isTauri()) {
    return tauriInvoke<LibraryFacets>("list_facets");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/facets`);
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibraryFacets>;
}

export async function getLibraryHealth(): Promise<LibraryHealthReport> {
  if (isTauri()) {
    return tauriInvoke<LibraryHealthReport>("library_health");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/health`);
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibraryHealthReport>;
}

export async function getLibraryDashboard(): Promise<LibraryDashboard> {
  if (isTauri()) {
    return tauriInvoke<LibraryDashboard>("library_dashboard");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/dashboard`);
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibraryDashboard>;
}

export async function getLibrarySafety(): Promise<LibrarySafetyState> {
  if (isTauri()) {
    return tauriInvoke<LibrarySafetyState>("library_safety");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/safety`);
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibrarySafetyState>;
}

export async function setLibraryWriteMode(
  writeMode: LibraryWriteMode,
): Promise<LibrarySafetyState> {
  const req = { write_mode: writeMode };
  if (isTauri()) {
    return tauriInvoke<LibrarySafetyState>("set_library_write_mode", { req });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/safety`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibrarySafetyState>;
}

export async function setBackupRetention(
  retentionDays: number,
): Promise<LibrarySafetyState> {
  if (isTauri()) {
    return tauriInvoke<LibrarySafetyState>("set_backup_retention", { retentionDays });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/safety/backup-retention`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ retention_days: retentionDays }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibrarySafetyState>;
}

export async function pruneBackupCopies(): Promise<BackupPruneReport> {
  if (isTauri()) {
    return tauriInvoke<BackupPruneReport>("prune_backup_copies");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/safety/prune`, {
    method: "POST",
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<BackupPruneReport>;
}

export async function listMutationPlans(): Promise<MutationPlanSummary[]> {
  if (isTauri()) {
    return tauriInvoke<MutationPlanSummary[]>("list_mutation_plans");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/mutations`);
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<MutationPlanSummary[]>;
}

// La bitácora paginada es solo-desktop (dirección desktop-only aprobada):
// el daemon web no expone estos endpoints.
function requireTauri(): void {
  if (!isTauri()) {
    throw new Error(
      "Esta función requiere la app de escritorio (Tauri); el daemon web no la expone.",
    );
  }
}

export async function listMutationPlansPage(
  filter: MutationPlanFilter,
): Promise<MutationPlanPage> {
  requireTauri();
  // El filtro se envía COMPLETO: kind/status siempre presentes, null = todos.
  return tauriInvoke<MutationPlanPage>("list_mutation_plans", { filter });
}

export async function getMutationPlanDetail(
  planId: string,
): Promise<MutationPlanDetail> {
  requireTauri();
  return tauriInvoke<MutationPlanDetail>("get_mutation_plan_detail", { planId });
}

export async function undoMutationPlan(planId: string): Promise<MutationUndoReport> {
  if (isTauri()) {
    return tauriInvoke<MutationUndoReport>("undo_mutation_plan", { planId });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/library/mutations/${encodeURIComponent(planId)}/undo`,
    { method: "POST" },
  );
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<MutationUndoReport>;
}

export async function reorganizePreview(req: ReorganizeRequest): Promise<ReorganizePreview> {
  if (isTauri()) {
    return tauriInvoke<ReorganizePreview>("reorganize_preview", { req });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/reorganize/preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<ReorganizePreview>;
}

export async function reorganizeApply(planId: string): Promise<ReorganizeApplyReport> {
  if (isTauri()) {
    return tauriInvoke<ReorganizeApplyReport>("reorganize_apply", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/reorganize/apply`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<ReorganizeApplyReport>;
}

export async function reorganizeUndo(): Promise<ReorganizeUndoReport> {
  if (isTauri()) {
    return tauriInvoke<ReorganizeUndoReport>("reorganize_undo");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/reorganize/undo`, {
    method: "POST",
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<ReorganizeUndoReport>;
}

export async function autotagPreview(
  req: AutoTagPreviewRequest = {},
): Promise<AutoTagPreviewResponse> {
  if (isTauri()) {
    return tauriInvoke<AutoTagPreviewResponse>("autotag_preview", { req });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/autotag/preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<AutoTagPreviewResponse>;
}

export async function autotagPlan(req: AutoTagApplyRequest): Promise<MutationPlanCreated> {
  if (isTauri()) {
    return tauriInvoke<MutationPlanCreated>("autotag_plan", { req });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/autotag/plan`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<MutationPlanCreated>;
}

export async function autotagApply(planId: string): Promise<AutoTagApplyReport> {
  if (isTauri()) {
    return tauriInvoke<AutoTagApplyReport>("autotag_apply", { planId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/autotag/apply`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ plan_id: planId }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<AutoTagApplyReport>;
}

export async function listGenres(): Promise<GenreCount[]> {
  if (isTauri()) {
    return tauriInvoke<GenreCount[]>("list_genres");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/genres`);
  return res.json() as Promise<GenreCount[]>;
}

export async function listLibraryRoots(): Promise<LibraryRoot[]> {
  if (isTauri()) {
    return tauriInvoke<LibraryRoot[]>("list_library_roots");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/roots`);
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibraryRoot[]>;
}

export async function addLibraryRoot(
  rootPath: string,
  label: string | null = null,
): Promise<LibraryRoot> {
  if (isTauri()) {
    return tauriInvoke<LibraryRoot>("add_library_root", { rootPath, label });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/roots`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ root_path: rootPath, label }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibraryRoot>;
}

export async function setLibraryRootWrite(
  rootPath: string,
  writeEnabled: boolean,
): Promise<LibraryRoot> {
  if (isTauri()) {
    return tauriInvoke<LibraryRoot>("set_library_root_write", { rootPath, writeEnabled });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/roots/write`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ root_path: rootPath, write_enabled: writeEnabled }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<LibraryRoot>;
}

export async function removeLibraryRoot(rootPath: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("remove_library_root", { rootPath });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/roots`, {
    method: "DELETE",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ root_path: rootPath }),
  });
  if (!res.ok) throw new Error(await res.text());
}

export async function scanLibrary(root: string): Promise<{ indexed_tracks: number }> {
  if (isTauri()) {
    const indexed_tracks = await tauriInvoke<number>("scan_library", { root });
    return { indexed_tracks };
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/scan`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ root }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<{ indexed_tracks: number }>;
}

export function getAlbumCoverUrl(albumId: string, size?: number, version?: number): string {
  const base = isTauri()
    ? `soulcrate-cover://localhost/album/${encodeURIComponent(albumId)}`
    : `${DAEMON_HTTP}/api/library/albums/${encodeURIComponent(albumId)}/cover`;
  const params = new URLSearchParams();
  if (size) params.set("size", String(size));
  if (version) params.set("v", String(version));
  const qs = params.toString();
  return qs ? `${base}?${qs}` : base;
}

export function getTrackCoverUrl(trackId: string, size?: number): string {
  const base = `soulcrate-cover://localhost/track/${encodeURIComponent(trackId)}`;
  return size ? `${base}?size=${size}` : base;
}

export function getArtistPhotoUrl(artistName: string, size?: number, version?: number): string {
  const base = `soulcrate-cover://localhost/artist/${encodeURIComponent(artistName)}`;
  const params = new URLSearchParams();
  if (size) params.set("size", String(size));
  if (version) params.set("v", String(version));
  const qs = params.toString();
  return qs ? `${base}?${qs}` : base;
}

export async function resolveReview(
  reviewId: string,
  status: "approved" | "rejected",
  selectedReleaseId?: number | null,
): Promise<void> {
  if (isTauri()) {
    await tauriInvoke("resolve_review", {
      reviewId,
      status,
      selectedReleaseId: selectedReleaseId ?? null,
    });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/reviews/${encodeURIComponent(reviewId)}/resolve`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ status, selected_release_id: selectedReleaseId ?? null }),
  });
  if (!res.ok) throw new Error(await res.text());
}

export async function listPendingReviews(): Promise<ReviewQueueItem[]> {
  if (isTauri()) {
    return tauriInvoke<ReviewQueueItem[]>("list_pending_reviews");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/reviews`);
  return res.json() as Promise<ReviewQueueItem[]>;
}

export async function getAlbum(albumId: string): Promise<AlbumWithTracks> {
  if (isTauri()) {
    return tauriInvoke<AlbumWithTracks>("get_album", { albumId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/albums/${encodeURIComponent(albumId)}`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<AlbumWithTracks>;
}
