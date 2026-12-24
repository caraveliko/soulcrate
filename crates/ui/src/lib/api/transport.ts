/**
 * Capa de transporte de la UI de Soulcrate.
 *
 * La URL base HTTP del daemon es configurable en build/serve mediante la
 * variable de entorno `VITE_DAEMON_HTTP` (por defecto `http://127.0.0.1:8787`).
 * Útil en la Raspberry Pi, donde el puerto 8787 puede estar ocupado por otro
 * servicio (p. ej. hermes-webui): permite apuntar la UI a otro puerto sin
 * parchear el código.
 *
 * Ejemplo:
 *   VITE_DAEMON_HTTP=http://127.0.0.1:9123 bun run build
 *   VITE_DAEMON_HTTP=http://127.0.0.1:9123 bun run dev
 *
 * La URL del WebSocket de eventos (`DAEMON_WS`) se deriva del mismo
 * host/puerto: http→ws, https→wss, ruta fija `/ws/events`.
 */

export const DEFAULT_DAEMON_HTTP = "http://127.0.0.1:8787";

/**
 * Normaliza la URL base HTTP tomada del entorno: recorta espacios y barras
 * finales; si viene vacía o indefinida, usa `DEFAULT_DAEMON_HTTP`.
 */
export function resolveDaemonHttp(value: string | undefined): string {
  const trimmed = value?.trim();
  if (!trimmed) return DEFAULT_DAEMON_HTTP;
  return trimmed.replace(/\/+$/, "");
}

/**
 * Deriva la URL del WebSocket de eventos a partir de la URL base HTTP:
 * http→ws, https→wss, ruta `/ws/events`, descartando query/hash y cualquier
 * ruta previa.
 */
export function deriveWsUrl(httpBase: string): string {
  const url = new URL(httpBase);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  url.pathname = "/ws/events";
  url.search = "";
  url.hash = "";
  return url.toString();
}

export const DAEMON_HTTP = resolveDaemonHttp(import.meta.env.VITE_DAEMON_HTTP);
export const DAEMON_WS = deriveWsUrl(DAEMON_HTTP);

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function tauriInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}
