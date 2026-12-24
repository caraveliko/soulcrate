import { describe, expect, it } from "vitest";
import {
  DAEMON_HTTP,
  DAEMON_WS,
  DEFAULT_DAEMON_HTTP,
  deriveWsUrl,
  resolveDaemonHttp,
} from "./transport";

describe("resolveDaemonHttp", () => {
  it("usa el default si el valor es undefined", () => {
    expect(resolveDaemonHttp(undefined)).toBe(DEFAULT_DAEMON_HTTP);
  });

  it("usa el default si el valor está vacío o solo tiene espacios", () => {
    expect(resolveDaemonHttp("")).toBe(DEFAULT_DAEMON_HTTP);
    expect(resolveDaemonHttp("   ")).toBe(DEFAULT_DAEMON_HTTP);
  });

  it("recorta espacios y barras finales", () => {
    expect(resolveDaemonHttp("  http://127.0.0.1:9123/  ")).toBe("http://127.0.0.1:9123");
    expect(resolveDaemonHttp("http://127.0.0.1:9123///")).toBe("http://127.0.0.1:9123");
  });

  it("respeta un host y puerto personalizados", () => {
    expect(resolveDaemonHttp("http://raspberrypi.local:9000")).toBe("http://raspberrypi.local:9000");
    expect(resolveDaemonHttp("https://soulcrate.example.com")).toBe("https://soulcrate.example.com");
  });
});

describe("deriveWsUrl", () => {
  it("convierte http en ws con la ruta /ws/events", () => {
    expect(deriveWsUrl("http://127.0.0.1:8787")).toBe("ws://127.0.0.1:8787/ws/events");
  });

  it("convierte https en wss", () => {
    expect(deriveWsUrl("https://soulcrate.example.com")).toBe("wss://soulcrate.example.com/ws/events");
  });

  it("respeta el puerto personalizado", () => {
    expect(deriveWsUrl("http://127.0.0.1:9123")).toBe("ws://127.0.0.1:9123/ws/events");
  });

  it("descarta query, hash y rutas previas", () => {
    expect(deriveWsUrl("http://127.0.0.1:8787/api?x=1#frag")).toBe(
      "ws://127.0.0.1:8787/ws/events",
    );
  });
});

describe("constantes exportadas", () => {
  it("sin VITE_DAEMON_HTTP apuntan al default 127.0.0.1:8787", () => {
    // En el entorno de test VITE_DAEMON_HTTP no está definida.
    expect(DAEMON_HTTP).toBe("http://127.0.0.1:8787");
    expect(DAEMON_WS).toBe("ws://127.0.0.1:8787/ws/events");
  });
});
