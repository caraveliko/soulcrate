import type { AudioFileMetadata } from "./library";

export interface TrackTagRecord {
  file_path: string;
  file_name: string;
  metadata: AudioFileMetadata;
  extended_tags: Record<string, string[]>;
}

export type TagFieldSummary =
  | { state: "empty" }
  | { state: "same"; value: string }
  | { state: "varies" };

export interface BatchTagInspection {
  files: TrackTagRecord[];
  common_fields: Record<string, TagFieldSummary>;
}

export interface BatchTagPatch {
  file_paths: string[];
  set_fields: Record<string, string>;
  remove_fields: string[];
}

export interface BatchTagApplyReport {
  plan_id: string;
  updated_files: number;
  reindexed_dirs: number;
  errors: string[];
}

export type ConvertMode = "tag_to_filename" | "filename_to_tag" | "tag_to_tag";

export interface ConvertRequest {
  mode: ConvertMode;
  file_paths: string[];
  pattern: string;
  target_field?: string | null;
  base_dir?: string | null;
}

export interface ConvertPreviewItem {
  file_path: string;
  matched: boolean;
  new_path: string | null;
  set_fields: Record<string, string>;
  warning: string | null;
}

export interface ConvertPreviewResponse {
  plan_id: string;
  mode: ConvertMode;
  items: ConvertPreviewItem[];
}

export interface ConvertApplyReport {
  applied_files: number;
  skipped_files: number;
  reindexed_dirs: number;
  errors: string[];
}

export type CaseMode = "upper" | "lower" | "title" | "title_preserve_upper";

export type TagAction =
  | { type: "case_conversion"; field: string; mode: CaseMode }
  | { type: "replace"; field: string; from: string; to: string; case_sensitive: boolean }
  | { type: "regex_replace"; field: string; pattern: string; replacement: string }
  | { type: "format_value"; field: string; format_string: string }
  | { type: "remove_fields"; fields: string[] }
  | { type: "remove_fields_except"; keep_fields: string[] }
  | {
      type: "auto_number";
      start_track: number;
      pad_width: number;
      save_total_tracks: boolean;
      reset_per_dir: boolean;
      disc_number: number | null;
      total_discs: number | null;
    };

export interface ActionRunRequest {
  file_paths: string[];
  actions: TagAction[];
}

export interface ActionPreviewItem {
  file_path: string;
  set_fields: Record<string, string>;
  remove_fields: string[];
}

export interface ActionPreviewResponse {
  plan_id: string;
  items: ActionPreviewItem[];
}

export interface ActionApplyReport {
  applied_files: number;
  reindexed_dirs: number;
  undo_batch_id: string | null;
  errors: string[];
}

export interface UndoReport {
  restored_files: number;
  reindexed_dirs: number;
  errors: string[];
}

export interface CoverArtInfo {
  mime_type: string;
  pic_type: string;
  size_bytes: number;
  data_base64: string;
}

export interface CoverArtOpReport {
  updated_files: number;
  exported_paths: string[];
  errors: string[];
}

export interface TagDiff {
  field: string;
  before: string | null;
  after: string | null;
}

export interface BatchTagPreviewItem {
  file_path: string;
  changes: TagDiff[];
  warning: string | null;
}

export interface BatchTagPreview {
  plan_id: string;
  file_count: number;
  items: BatchTagPreviewItem[];
}
