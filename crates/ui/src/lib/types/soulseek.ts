export interface DownloadRecord {
  id: string;
  batch_id: string | null;
  soulseek_username: string;
  remote_path: string;
  staging_path: string | null;
  total_bytes: number;
  downloaded_bytes: number;
  status: string;
  retry_count: number;
  max_retries: number;
  error_message: string | null;
}

export interface SoulseekCredentials {
  server_addr: string;
  username: string;
  password: string;
  listen_port: number;
}

export interface SoulseekStatus {
  connected: boolean;
  listen_port: number | null;
  upload_limit_bps: number | null;
  shared_dirs: string[];
  away: boolean;
}

export interface AntiLeecherSettings {
  enabled: boolean;
  min_shared_files: number;
  min_shared_folders: number;
  min_shared_bytes: number;
  cache_ttl_secs: number;
  verify_timeout_secs: number;
  allowlist: string[];
  blocklist: string[];
}

export interface AntiLeecherStatus {
  settings: AntiLeecherSettings;
  cached_verdicts: number;
}

export interface SoulseekUpload {
  id: number;
  username: string;
  remote_path: string;
  total_bytes: number;
  uploaded_bytes: number;
  status: string;
  error_message: string | null;
  started_at: string;
  updated_at: string;
}

export interface SoulseekRoomUser {
  username: string;
  status: number;
  upload_speed: number;
  shared_files: number;
  shared_folders: number;
  slots_full: boolean;
  country_code: string;
}

export interface SoulseekRoom {
  name: string;
  owner: string | null;
  operators: string[];
  users: SoulseekRoomUser[];
}

export interface SoulseekRoomMessage {
  id: number;
  room: string;
  username: string;
  message: string;
  from_self: boolean;
  timestamp: string;
}

export interface SoulseekRoomSummary {
  name: string;
  users: number;
}

export interface SoulseekContact {
  username: string;
  /** 0 offline, 1 away, 2 online */
  status: number;
  privileged: boolean;
  avg_speed_bps: number;
  shared_files: number;
  shared_folders: number;
  added_at: string;
  last_seen_at: string | null;
}

export interface SoulseekChatMessage {
  id: number;
  username: string;
  direction: "in" | "out";
  message: string;
  timestamp: string;
}

export interface SoulseekFileEntry {
  path: string;
  size_bytes: number;
  extension: string;
  bitrate_kbps: number | null;
  duration_secs: number | null;
}

export interface AlbumSearchGroup {
  username: string;
  folder: string;
  /** Audio files of the group; the only ones counted for size/score/is_lossless. */
  files: SoulseekFileEntry[];
  /**
   * Non-audio files of the same folder (.cue/.log/.m3u, covers…). Contract
   * change LOTE N6b: populated by the daemon aggregator and enqueued together
   * with `files` on "Descargar álbum", so a FLAC image keeps its CUE sheet.
   */
  sidecars: SoulseekFileEntry[];
  total_size_bytes: number;
  /** True only when EVERY audio file of the group is lossless (LOTE N6b). */
  is_lossless: boolean;
  free_slots: boolean;
  avg_speed_bps: number;
  queue_length: number;
  score: number;
}

export interface UserDirectoryTree {
  username: string;
  files: SoulseekFileEntry[];
}

// --- Fase 3: salud, reorganización y auto-etiquetado masivo ---
