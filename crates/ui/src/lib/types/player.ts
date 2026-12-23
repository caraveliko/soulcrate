export interface PlayableTrack {
  track_id: string;
  file_path: string;
  title: string;
  artist: string;
  album: string;
  duration_ms: number;
}

export type PlaybackState = "stopped" | "playing" | "paused";
export type ReplayGainMode = "off" | "track" | "album";

export interface PlayerSnapshot {
  state: PlaybackState;
  current_track: PlayableTrack | null;
  queue_index: number;
  queue_len: number;
  position_ms: number;
  duration_ms: number;
  volume: number;
  muted: boolean;
  replay_gain_mode: ReplayGainMode;
}
