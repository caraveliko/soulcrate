import { fetchAlbumCover } from "../api";

let brokenAlbums = $state<Set<string>>(new Set());
let albumVersions = $state<Record<string, number>>({});

const queue: string[] = [];
const attempted = new Set<string>();
let active = 0;

function pump() {
  while (active < 2 && queue.length > 0) {
    const albumId = queue.shift()!;
    active += 1;
    void fetchAlbumCover(albumId, false)
      .then((found) => {
        if (found) markAlbumCoverUpdated(albumId);
      })
      .catch(() => {})
      .finally(() => {
        active -= 1;
        pump();
      });
  }
}

export function isAlbumCoverBroken(albumId: string): boolean {
  return brokenAlbums.has(albumId);
}

export function getAlbumCoverVersion(albumId: string): number | undefined {
  return albumVersions[albumId];
}

export function markAlbumCoverBroken(albumId: string, autoFetch = true) {
  if (!brokenAlbums.has(albumId)) {
    const next = new Set(brokenAlbums);
    next.add(albumId);
    brokenAlbums = next;
  }
  if (autoFetch && !attempted.has(albumId)) {
    attempted.add(albumId);
    queue.push(albumId);
    pump();
  }
}

export function markAlbumCoverUpdated(albumId: string, version = Date.now()) {
  if (brokenAlbums.has(albumId)) {
    const next = new Set(brokenAlbums);
    next.delete(albumId);
    brokenAlbums = next;
  }
  albumVersions = { ...albumVersions, [albumId]: version };
}
