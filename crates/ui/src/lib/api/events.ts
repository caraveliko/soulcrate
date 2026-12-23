import type { AppEvent } from "../types";
import { DAEMON_WS, isTauri } from "./transport";

export async function subscribeEvents(onEvent: (ev: AppEvent) => void): Promise<() => void> {
  if (isTauri()) {
    const { listen } = await import("@tauri-apps/api/event");
    const unlisten = await listen<AppEvent>("soulcrate-event", (event) => {
      onEvent(event.payload);
    });
    return unlisten;
  }

  const ws = new WebSocket(DAEMON_WS);
  ws.onmessage = (msg) => {
    try {
      onEvent(JSON.parse(String(msg.data)) as AppEvent);
    } catch {
      // ignore malformed frames
    }
  };
  return () => ws.close();
}
