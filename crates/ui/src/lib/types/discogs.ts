export interface ReviewQueueItem {
  id: string;
  batch_id: string;
  staging_dir: string;
  detected_artist: string | null;
  detected_album: string | null;
  track_count: number;
  best_score: number;
  candidates_json: string;
  status: string;
  selected_release_id: number | null;
  created_at: string;
  resolved_at: string | null;
}

export interface DiscogsSearchQuery {
  artist: string;
  album: string;
  year: number | null;
}

export interface DiscogsSearchResult {
  release_id: number;
  master_id: number | null;
  title: string;
  year: number | null;
  thumb_url: string | null;
}

export interface DiscogsTrack {
  position: string;
  title: string;
  artist: string | null;
  composer: string | null;
  mix_artist: string | null;
  duration_ms: number | null;
}

export interface DiscogsRelease {
  release_id: number;
  master_id: number | null;
  artist: string;
  title: string;
  year: number | null;
  genres: string[];
  styles: string[];
  label: string | null;
  catalog_number: string | null;
  country: string | null;
  format: string | null;
  barcode: string | null;
  cover_url: string | null;
  cover_urls: string[];
  tracklist: DiscogsTrack[];
}

export interface DiscogsApplyRequest {
  release_id: number;
  file_paths: string[];
  embed_cover: boolean;
  cover_url: string | null;
  use_style_as_genre: boolean;
}

export interface DiscogsApplyReport {
  applied_files: number;
  embedded_cover: boolean;
  reindexed_dirs: number;
  errors: string[];
}

export interface MatchScoreBreakdown {
  artist_score: number;
  album_score: number;
  track_count_score: number;
  duration_score: number;
  total: number;
}

export interface ScoredCandidate {
  release: DiscogsRelease;
  breakdown: MatchScoreBreakdown;
}

export interface AutoTagPreviewRequest {
  album_ids?: string[] | null;
  limit?: number | null;
}

export interface AutoTagCandidateSummary {
  release_id: number;
  title: string;
  artist: string;
  year: number | null;
  score: number;
  cover_url: string | null;
}

export interface AutoTagPreviewItem {
  album_id: string;
  album_artist: string;
  album_title: string;
  year: number | null;
  best_score: number | null;
  status: string;
  candidates: AutoTagCandidateSummary[];
}

export interface AutoTagPreviewResponse {
  items: AutoTagPreviewItem[];
}

export interface AutoTagAssignment {
  album_id: string;
  release_id: number;
}

export interface AutoTagApplyRequest {
  assignments: AutoTagAssignment[];
  embed_cover: boolean;
  use_style_as_genre: boolean;
}

export interface AutoTagApplyReport {
  applied_albums: number;
  applied_files: number;
  reindexed_dirs: number;
  errors: string[];
}

// --- Fase 4: biblioteca personal ---
