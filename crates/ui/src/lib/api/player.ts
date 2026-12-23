import type { PlayerSnapshot, ReplayGainMode } from "../types";
import { DAEMON_HTTP, isTauri, tauriInvoke } from "./transport";

export async function getPlayerSnapshot(): Promise<PlayerSnapshot> {
  if (isTauri()) {
    return tauriInvoke<PlayerSnapshot>("player_snapshot");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/player/status`);
  return res.json() as Promise<PlayerSnapshot>;
}

export type PlayerCommand =
  | { action: "play" }
  | { action: "pause" }
  | { action: "stop" }
  | { action: "next" }
  | { action: "previous" }
  | { action: "seek"; position_ms: number }
  | { action: "set_volume"; volume: number }
  | { action: "set_muted"; muted: boolean }
  | { action: "set_replay_gain"; mode: ReplayGainMode };

export async function sendPlayerCommand(cmd: PlayerCommand): Promise<void> {
  if (isTauri()) {
    switch (cmd.action) {
      case "play":
        await tauriInvoke("player_play");
        return;
      case "pause":
        await tauriInvoke("player_pause");
        return;
      case "stop":
        await tauriInvoke("player_stop");
        return;
      case "next":
        await tauriInvoke("player_next");
        return;
      case "previous":
        await tauriInvoke("player_previous");
        return;
      case "seek":
        await tauriInvoke("player_seek", { positionMs: cmd.position_ms });
        return;
      case "set_volume":
        await tauriInvoke("player_set_volume", { volume: cmd.volume });
        return;
      case "set_muted":
        await tauriInvoke("player_set_muted", { muted: cmd.muted });
        return;
      case "set_replay_gain":
        await tauriInvoke("player_set_replay_gain", { mode: cmd.mode });
        return;
    }
  }
  await fetch(`${DAEMON_HTTP}/api/player/command`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(cmd),
  });
}

export async function enqueueTracks(
  trackIds: string[],
  playNext = false,
): Promise<PlayerSnapshot> {
  if (isTauri()) {
    return tauriInvoke<PlayerSnapshot>("player_enqueue", { trackIds, playNext });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/player/enqueue`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ track_ids: trackIds, play_next: playNext }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<PlayerSnapshot>;
}

export async function playTracks(trackIds: string[], startIndex = 0): Promise<PlayerSnapshot> {
  if (isTauri()) {
    return tauriInvoke<PlayerSnapshot>("player_play_tracks", { trackIds, startIndex });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/player/play-tracks`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ track_ids: trackIds, start_index: startIndex }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<PlayerSnapshot>;
}

export async function playAlbum(albumId: string, startIndex = 0): Promise<PlayerSnapshot> {
  if (isTauri()) {
    return tauriInvoke<PlayerSnapshot>("player_play_album", { albumId, startIndex });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/player/play-album`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ album_id: albumId, start_index: startIndex }),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<PlayerSnapshot>;
}
