export interface RunConversionRequest {
  input_files: string[];
  output_dir: string;
  target_format: "flac" | "mp3" | "opus" | "aac" | "wav";
  bitrate_kbps: number | null;
  lossy_to_lossless_policy: "block" | "warn" | "allow";
}

export interface ConversionReport {
  job_id: string;
  output_files: string[];
  warnings: string[];
}
