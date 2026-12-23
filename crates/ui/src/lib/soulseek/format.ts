import type { DownloadRecord } from "../types";

export interface UploadItem {
  key: string;
  id?: number;
  username: string;
  path: string;
  uploaded: number;
  total: number;
  speed: number;
  status: string;
  error: string | null;
}

export function isUploadActive(item: UploadItem): boolean {
  return item.status === "queued" || item.status === "requesting" || item.status === "uploading";
}

export function contactStatusLabel(status: number): string {
  if (status === 2) return "En línea";
  if (status === 1) return "Ausente";
  return "Desconectado";
}

export function formatTimestamp(ts: string): string {
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

export function uploadPercent(item: UploadItem): number {
  if (item.total <= 0) return 0;
  return Math.min(100, Math.round((item.uploaded / item.total) * 100));
}

export function formatMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function formatSpeed(bps: number): string {
  if (bps <= 0) return "—";
  if (bps >= 1024 * 1024) return `${(bps / (1024 * 1024)).toFixed(1)} MB/s`;
  return `${Math.round(bps / 1024)} KB/s`;
}

export function downloadPercent(dl: DownloadRecord): number {
  if (dl.total_bytes <= 0) return 0;
  return Math.min(100, Math.round((dl.downloaded_bytes / dl.total_bytes) * 100));
}
