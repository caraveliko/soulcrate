import type {
  AlbumSearchGroup,
  AntiLeecherSettings,
  AntiLeecherStatus,
  DownloadRecord,
  SoulseekChatMessage,
  SoulseekContact,
  SoulseekCredentials,
  SoulseekRoom,
  SoulseekRoomMessage,
  SoulseekRoomSummary,
  SoulseekStatus,
  SoulseekUpload,
  UserDirectoryTree,
} from "../types";
import { DAEMON_HTTP, isTauri, tauriInvoke } from "./transport";

export async function listDownloads(): Promise<DownloadRecord[]> {
  if (isTauri()) {
    return tauriInvoke<DownloadRecord[]>("list_downloads");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/downloads`);
  return res.json() as Promise<DownloadRecord[]>;
}

export async function soulseekConnect(creds: SoulseekCredentials): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_connect", { creds });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/connect`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(creds),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekDisconnect(): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_disconnect");
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/disconnect`, {
    method: "POST",
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekStatus(): Promise<SoulseekStatus> {
  if (isTauri()) {
    return tauriInvoke<SoulseekStatus>("soulseek_status");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/status`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekStatus>;
}

export async function soulseekUpdateShares(dirs: string[]): Promise<number> {
  if (isTauri()) {
    return tauriInvoke<number>("soulseek_update_shares", { dirs });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/shares`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ dirs }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  const data = (await res.json()) as { indexed_files: number };
  return data.indexed_files;
}

export async function soulseekSearch(query: string): Promise<string> {
  if (isTauri()) {
    return tauriInvoke<string>("soulseek_search", { query });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/search`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ query }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  const data = (await res.json()) as { search_id: string };
  return data.search_id;
}

export async function soulseekSearchResults(searchId: string): Promise<AlbumSearchGroup[]> {
  if (isTauri()) {
    return tauriInvoke<AlbumSearchGroup[]>("soulseek_search_results", { searchId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/search/${searchId}`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<AlbumSearchGroup[]>;
}

export async function soulseekRoomSearch(room: string, query: string): Promise<string> {
  if (isTauri()) {
    return tauriInvoke<string>("soulseek_room_search", { room, query });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/soulseek/rooms/${encodeURIComponent(room)}/search`,
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ query }),
    },
  );
  if (!res.ok) {
    throw new Error(await res.text());
  }
  const data = (await res.json()) as { search_id: string };
  return data.search_id;
}

export async function soulseekBrowseUser(username: string): Promise<UserDirectoryTree> {
  if (isTauri()) {
    return tauriInvoke<UserDirectoryTree>("soulseek_browse_user", { username });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/soulseek/users/${encodeURIComponent(username)}/browse`,
  );
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<UserDirectoryTree>;
}

export async function soulseekAntiLeecherStatus(): Promise<AntiLeecherStatus> {
  if (isTauri()) {
    return tauriInvoke<AntiLeecherStatus>("soulseek_anti_leecher_status");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/anti-leecher`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<AntiLeecherStatus>;
}

export async function soulseekUpdateAntiLeecher(
  settings: AntiLeecherSettings,
): Promise<AntiLeecherStatus> {
  if (isTauri()) {
    return tauriInvoke<AntiLeecherStatus>("soulseek_update_anti_leecher", { settings });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/anti-leecher`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(settings),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<AntiLeecherStatus>;
}

export async function soulseekEnqueueAlbum(
  username: string,
  files: string[],
  batchId: string | null = null,
): Promise<string[]> {
  if (isTauri()) {
    return tauriInvoke<string[]>("soulseek_enqueue_album", { username, files, batchId });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/download`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ username, files, batch_id: batchId }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<string[]>;
}

export async function soulseekCancelDownload(downloadId: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_cancel_download", { downloadId });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/downloads/${downloadId}/cancel`, {
    method: "POST",
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekListContacts(): Promise<SoulseekContact[]> {
  if (isTauri()) {
    return tauriInvoke<SoulseekContact[]>("soulseek_list_contacts");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/contacts`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekContact[]>;
}

export async function soulseekAddContact(username: string): Promise<SoulseekContact> {
  if (isTauri()) {
    return tauriInvoke<SoulseekContact>("soulseek_add_contact", { username });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/contacts`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ username }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekContact>;
}

export async function soulseekRemoveContact(username: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_remove_contact", { username });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/contacts/${encodeURIComponent(username)}`, {
    method: "DELETE",
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekRefreshContact(username: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_refresh_contact", { username });
    return;
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/soulseek/contacts/${encodeURIComponent(username)}/refresh`,
    { method: "POST" },
  );
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekChatHistory(
  username: string,
  limit = 200,
): Promise<SoulseekChatMessage[]> {
  if (isTauri()) {
    return tauriInvoke<SoulseekChatMessage[]>("soulseek_chat_history", { username, limit });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/soulseek/chat/${encodeURIComponent(username)}?limit=${limit}`,
  );
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekChatMessage[]>;
}

export async function soulseekSendChat(
  username: string,
  message: string,
): Promise<SoulseekChatMessage> {
  if (isTauri()) {
    return tauriInvoke<SoulseekChatMessage>("soulseek_send_chat", { username, message });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/chat/${encodeURIComponent(username)}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ message }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekChatMessage>;
}

export async function soulseekSetAway(away: boolean): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_set_away", { away });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/away`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ away }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekListUploads(limit = 100): Promise<SoulseekUpload[]> {
  if (isTauri()) {
    return tauriInvoke<SoulseekUpload[]>("soulseek_list_uploads", { limit });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/uploads?limit=${limit}`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekUpload[]>;
}

export async function soulseekCancelUpload(username: string, remotePath: string): Promise<boolean> {
  if (isTauri()) {
    return tauriInvoke<boolean>("soulseek_cancel_upload", { username, remotePath });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/uploads/cancel`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ username, remote_path: remotePath }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<boolean>;
}

export async function soulseekSetUploadLimit(limitBps: number | null): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_set_upload_limit", { limitBps });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/uploads/limit`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ limit_bps: limitBps }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekProcessStagedDownloads(): Promise<number> {
  if (isTauri()) {
    return tauriInvoke<number>("soulseek_process_staged_downloads");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/downloads/process`, {
    method: "POST",
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return (await res.json()) as number;
}

export async function soulseekListRooms(): Promise<SoulseekRoom[]> {
  if (isTauri()) {
    return tauriInvoke<SoulseekRoom[]>("soulseek_list_rooms");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/rooms`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekRoom[]>;
}

export async function soulseekJoinRoom(room: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_join_room", { room });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/rooms`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ room }),
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekLeaveRoom(room: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_leave_room", { room });
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/rooms/${encodeURIComponent(room)}`, {
    method: "DELETE",
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}

export async function soulseekRoomHistory(room: string, limit = 200): Promise<SoulseekRoomMessage[]> {
  if (isTauri()) {
    return tauriInvoke<SoulseekRoomMessage[]>("soulseek_room_history", { room, limit });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/soulseek/rooms/${encodeURIComponent(room)}/messages?limit=${limit}`,
  );
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekRoomMessage[]>;
}

export async function soulseekSendRoomMessage(
  room: string,
  message: string,
): Promise<SoulseekRoomMessage> {
  if (isTauri()) {
    return tauriInvoke<SoulseekRoomMessage>("soulseek_send_room_message", { room, message });
  }
  const res = await fetch(
    `${DAEMON_HTTP}/api/soulseek/rooms/${encodeURIComponent(room)}/messages`,
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ message }),
    },
  );
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekRoomMessage>;
}

export async function soulseekRoomDirectory(): Promise<SoulseekRoomSummary[]> {
  if (isTauri()) {
    return tauriInvoke<SoulseekRoomSummary[]>("soulseek_room_directory");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/room-directory`);
  if (!res.ok) {
    throw new Error(await res.text());
  }
  return res.json() as Promise<SoulseekRoomSummary[]>;
}

export async function soulseekRefreshRoomDirectory(): Promise<void> {
  if (isTauri()) {
    await tauriInvoke<void>("soulseek_refresh_room_directory");
    return;
  }
  const res = await fetch(`${DAEMON_HTTP}/api/soulseek/room-directory/refresh`, {
    method: "POST",
  });
  if (!res.ok) {
    throw new Error(await res.text());
  }
}
