export interface SearchHit {
  track_id: string;
  album_id: string;
  artist: string;
  album_artist: string;
  album_title: string;
  track_title: string;
  tags_text: string;
  year: number | null;
  format: string;
  rank: number;
  snippet?: string;
}

export interface AppEvent {
  type: string;
  payload: Record<string, unknown>;
}

export interface AlbumTrack {
  id: string;
  album_id: string;
  disc_number: number;
  track_number: number;
  title: string;
  artist: string;
  file_path: string;
  codec: string;
  duration_ms: number;
  missing_at?: string | null;
}

export interface AlbumWithTracks {
  album: Album;
  tracks: AlbumTrack[];
}

export interface LibraryRoot {
  root_path: string;
  label: string | null;
  scan_enabled: boolean;
  write_enabled: boolean;
  last_scanned_at: string | null;
  created_at: string;
  updated_at: string;
}

export type SortDirection = "asc" | "desc";
export type AlbumSortField = "artist" | "title" | "year" | "added_at" | "tracks" | "duration";
export type ArtistSortField = "name" | "albums" | "tracks" | "duration";
export type TrackSortField =
  | "title"
  | "artist"
  | "album"
  | "year"
  | "added_at"
  | "duration"
  | "play_count"
  | "relevance";

export interface AlbumQuery {
  genre?: string | null;
  artist?: string | null;
  year_min?: number | null;
  year_max?: number | null;
  format?: string | null;
  lossless?: boolean | null;
  favorites_only?: boolean;
  sort?: AlbumSortField;
  direction?: SortDirection;
  limit?: number;
  offset?: number;
}

export interface AlbumPage {
  items: Album[];
  total: number;
  limit: number;
  offset: number;
}

export interface ArtistQuery {
  search?: string | null;
  genre?: string | null;
  sort?: ArtistSortField;
  direction?: SortDirection;
  limit?: number;
  offset?: number;
}

export interface ArtistSummary {
  name: string;
  album_count: number;
  track_count: number;
  total_duration_ms: number;
  first_year: number | null;
  last_year: number | null;
  sample_album_ids: string[];
}

export interface ArtistPage {
  items: ArtistSummary[];
  total: number;
  limit: number;
  offset: number;
}

export interface TrackQuery {
  genre?: string | null;
  artist?: string | null;
  album_id?: string | null;
  year_min?: number | null;
  year_max?: number | null;
  format?: string | null;
  lossless?: boolean | null;
  search?: string | null;
  favorites_only?: boolean;
  min_rating?: number | null;
  sort?: TrackSortField;
  direction?: SortDirection;
  limit?: number;
  offset?: number;
}

export interface TrackListItem {
  id: string;
  album_id: string;
  disc_number: number;
  track_number: number;
  title: string;
  artist: string;
  album_title: string;
  album_artist: string;
  year: number | null;
  duration_ms: number;
  file_path: string;
  codec: string;
  format: string;
  is_lossless: boolean;
  bitrate_kbps: number | null;
  sample_rate_hz: number;
  bit_depth: number | null;
  channels: number;
  play_count: number;
  last_played_at: string | null;
  added_at: string;
  missing_at: string | null;
  favorite: boolean;
  rating: number | null;
  snippet: string | null;
}

export interface TrackPage {
  items: TrackListItem[];
  total: number;
  limit: number;
  offset: number;
}

export interface FacetCount {
  name: string;
  count: number;
}

export interface YearCount {
  year: number;
  count: number;
}

export interface FormatCount {
  format: string;
  is_lossless: boolean;
  count: number;
}

export interface LibraryFacets {
  genres: FacetCount[];
  years: YearCount[];
  formats: FormatCount[];
}

export interface AudioFileMetadata {
  title: string | null;
  artist: string | null;
  album_artist: string | null;
  album: string | null;
  year: number | null;
  track_number: number | null;
  total_tracks: number | null;
  disc_number: number | null;
  total_discs: number | null;
  genre: string | null;
  style: string | null;
  label: string | null;
  catalog_number: string | null;
  country: string | null;
  discogs_release_id: number | null;
  discogs_format: string | null;
  duration_ms: number;
  sample_rate_hz: number;
  bitrate_kbps: number | null;
  format: string;
  has_cover_art: boolean;
}

export interface Album {
  id: string;
  album_artist: string;
  title: string;
  year: number | null;
  format: string;
  is_lossless: boolean;
  total_discs: number;
  total_tracks: number;
  total_duration_ms: number;
  root_path: string;
  cover_path: string | null;
  discogs_release_id: number | null;
  label: string | null;
  catalog_number: string | null;
}

export interface GenreCount {
  name: string;
  count: number;
}

export interface HealthAlbumRef {
  id: string;
  album_artist: string;
  title: string;
  year: number | null;
  format: string;
  is_lossless: boolean;
  total_tracks: number;
  root_path: string;
  cover_path: string | null;
  discogs_release_id: number | null;
}

export interface FileHealthIssue {
  track_id: string;
  album_id: string;
  title: string;
  artist: string;
  album_title: string;
  album_artist: string;
  format: string;
  is_lossless: boolean;
  file_path: string;
  missing_at: string | null;
}

export interface DuplicateAlbumGroup {
  normalized_key: string;
  albums: HealthAlbumRef[];
}

export interface LossyDuplicateGroup {
  key: string;
  lossless: HealthAlbumRef[];
  lossy: HealthAlbumRef[];
}

export interface IncompleteAlbumInfo {
  album: HealthAlbumRef;
  issues: string[];
}

export interface LibraryHealthReport {
  total_albums: number;
  total_tracks: number;
  total_missing_tracks: number;
  total_duplicate_groups: number;
  total_lossy_upgrade_groups: number;
  total_incomplete_albums: number;
  missing_tracks: FileHealthIssue[];
  duplicate_albums: DuplicateAlbumGroup[];
  lossy_upgrades: LossyDuplicateGroup[];
  incomplete_albums: IncompleteAlbumInfo[];
}

export interface ReorganizeRequest {
  root: string;
  path_template: string;
  album_ids?: string[] | null;
}

export interface ReorganizePreviewItem {
  track_id: string;
  album_id: string;
  title: string;
  current_path: string;
  new_path: string;
  changed: boolean;
  warning: string | null;
}

export interface ReorganizePreview {
  plan_id: string;
  items: ReorganizePreviewItem[];
  changed_files: number;
  conflicts: number;
}

export interface ReorganizeApplyReport {
  moved_files: number;
  skipped_files: number;
  updated_albums: number;
  conflicts: number;
  errors: string[];
}

export interface ReorganizeUndoReport {
  restored_files: number;
  updated_albums: number;
  errors: string[];
}

export interface DashboardDecade {
  decade: number;
  albums: number;
}

export interface DashboardTopTrack {
  track_id: string;
  title: string;
  artist: string;
  album_title: string;
  play_count: number;
  last_played_at: string | null;
  duration_ms: number;
  format: string;
  is_lossless: boolean;
}

export interface LibraryDashboard {
  total_albums: number;
  total_tracks: number;
  total_duration_ms: number;
  lossless_albums: number;
  lossy_albums: number;
  total_plays: number;
  added_last_30_days: number;
  recently_added: Album[];
  top_played: DashboardTopTrack[];
  decades: DashboardDecade[];
}
