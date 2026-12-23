// --- Fase 4.1: seguridad de biblioteca ---

export type LibraryWriteMode = "read_only" | "approval_required";

export interface LibrarySafetyState {
  write_mode: LibraryWriteMode;
  backup_dir: string;
  backup_retention_days: number;
  pending_plans: number;
  applied_plans: number;
  can_undo_tags: boolean;
  can_undo_reorganize: boolean;
}

export interface BackupPruneReport {
  pruned_plan_dirs: number;
  pruned_staged_files: number;
  bytes_freed: number;
}

export interface SetLibraryRootWriteRequest {
  root_path: string;
  write_enabled: boolean;
}

export interface MutationPlanCreated {
  plan_id: string;
  kind: string;
  file_count: number;
  description: string;
}

export interface MutationPlanSummary {
  id: string;
  kind: string;
  status: string;
  description: string | null;
  file_count: number;
  created_at: string;
  applied_at: string | null;
  undone_at: string | null;
}

export interface MutationUndoReport {
  plan_id: string | null;
  restored_files: number;
  moved_back_files: number;
  removed_files: number;
  reindexed_dirs: number;
  errors: string[];
}
