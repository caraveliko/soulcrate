export const DAEMON_HTTP = "http://127.0.0.1:8787";
export const DAEMON_WS = "ws://127.0.0.1:8787/ws/events";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function tauriInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}
