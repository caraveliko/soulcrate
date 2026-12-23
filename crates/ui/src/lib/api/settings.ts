import { DAEMON_HTTP, isTauri, tauriInvoke } from "./transport";

export interface UiSettingsEnvelope {
  settings: Record<string, unknown> | null;
}

export async function fetchBackendSettings(): Promise<Record<string, unknown> | null> {
  if (isTauri()) {
    return tauriInvoke<Record<string, unknown> | null>("get_ui_settings");
  }
  const res = await fetch(`${DAEMON_HTTP}/api/settings`);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  const data = (await res.json()) as UiSettingsEnvelope;
  return data.settings ?? null;
}

export async function saveBackendSettings(
  settings: Record<string, unknown>,
): Promise<Record<string, unknown> | null> {
  if (isTauri()) {
    return tauriInvoke<Record<string, unknown> | null>("save_ui_settings", { settings });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/settings`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ settings }),
  });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  const data = (await res.json()) as UiSettingsEnvelope;
  return data.settings ?? null;
}
