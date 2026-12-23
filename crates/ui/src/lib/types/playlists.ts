import type { Album, TrackListItem, TrackQuery } from "./library";

export type PlaylistKind = "static" | "smart";

export interface Playlist {
  id: string;
  name: string;
  description: string | null;
  kind: PlaylistKind;
  filter: TrackQuery | null;
  track_count: number;
  created_at: string;
  updated_at: string;
}

export interface PlaylistCreateRequest {
  name: string;
  description?: string | null;
  kind: PlaylistKind;
  filter?: TrackQuery | null;
}

export interface PlaylistWithTracks {
  playlist: Playlist;
  items: TrackListItem[];
  total: number;
}

export type FavoriteKind = "track" | "album";

export interface FavoriteSetRequest {
  item_type: FavoriteKind;
  item_id: string;
  favorite: boolean;
}

export interface RatingSetRequest {
  item_type: FavoriteKind;
  item_id: string;
  rating: number | null;
}
