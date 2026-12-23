import type {
  FavoriteKind,
  Playlist,
  PlaylistCreateRequest,
  PlaylistWithTracks,
} from "../types";
import { DAEMON_HTTP, isTauri, tauriInvoke } from "./transport";

export async function listPlaylists(): Promise<Playlist[]> {
  if (isTauri()) {
    return tauriInvoke<Playlist[]>("list_playlists");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/playlists`);
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<Playlist[]>;
}

export async function createPlaylist(req: PlaylistCreateRequest): Promise<Playlist> {
  if (isTauri()) {
    return tauriInvoke<Playlist>("create_playlist", { req });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/playlists`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<Playlist>;
}

export async function getPlaylist(playlistId: string): Promise<PlaylistWithTracks> {
  if (isTauri()) {
    return tauriInvoke<PlaylistWithTracks>("get_playlist", { playlistId });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/library/playlists/${encodeURIComponent(playlistId)}`,
  );
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<PlaylistWithTracks>;
}

export async function deletePlaylist(playlistId: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("delete_playlist", { playlistId });
    return;
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/library/playlists/${encodeURIComponent(playlistId)}`,
    { method: "DELETE" },
  );
  if (!res.ok) throw new Error(await res.text());
}

export async function addTracksToPlaylist(
  playlistId: string,
  trackIds: string[],
): Promise<PlaylistWithTracks> {
  if (isTauri()) {
    return tauriInvoke<PlaylistWithTracks>("add_playlist_tracks", {
      playlistId,
      req: { track_ids: trackIds },
    });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/library/playlists/${encodeURIComponent(playlistId)}/tracks`,
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ track_ids: trackIds }),
    },
  );
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<PlaylistWithTracks>;
}

export async function removeTrackFromPlaylist(
  playlistId: string,
  trackId: string,
): Promise<PlaylistWithTracks> {
  if (isTauri()) {
    return tauriInvoke<PlaylistWithTracks>("remove_playlist_track", { playlistId, trackId });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/library/playlists/${encodeURIComponent(playlistId)}/tracks/${encodeURIComponent(trackId)}`,
    { method: "DELETE" },
  );
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<PlaylistWithTracks>;
}

export async function setFavorite(
  itemType: FavoriteKind,
  itemId: string,
  favorite: boolean,
): Promise<void> {
  const req = { item_type: itemType, item_id: itemId, favorite };
  if (isTauri()) {
    await tauriInvoke<void>("set_favorite", { req });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/favorites`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
}

export async function setRating(
  itemType: FavoriteKind,
  itemId: string,
  rating: number | null,
): Promise<void> {
  const req = { item_type: itemType, item_id: itemId, rating };
  if (isTauri()) {
    await tauriInvoke<void>("set_rating", { req });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/library/ratings`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
}
