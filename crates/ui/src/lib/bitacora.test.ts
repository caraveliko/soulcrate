import { describe, expect, it } from "vitest";
import {
  canUndoPlan,
  kindLabel,
  statusLabel,
  statusTone,
  KIND_OPTIONS,
  PAGE_SIZE,
  STATUS_OPTIONS,
} from "./bitacora";

describe("kindLabel", () => {
  it("traduce los kinds verificados en código", () => {
    expect(kindLabel("tag_patch")).toBe("Edición de tags");
    expect(kindLabel("tag_convert")).toBe("Conversión de formato");
    expect(kindLabel("tag_actions")).toBe("Acciones de tags");
    expect(kindLabel("tag_health")).toBe("Corrección de salud de tags");
    expect(kindLabel("cover_export")).toBe("Export de carátula");
    expect(kindLabel("cover_import")).toBe("Import de carátula");
    expect(kindLabel("cover_remove")).toBe("Eliminación de carátula");
    expect(kindLabel("reorganize")).toBe("Reorganización");
    expect(kindLabel("autotag_apply")).toBe("Auto-etiquetado Discogs");
  });

  it("muestra un kind desconocido tal cual (fallback del spec)", () => {
    expect(kindLabel("kind_del_futuro")).toBe("kind_del_futuro");
  });

  it("expone los 9 kinds como opciones de filtro", () => {
    expect(KIND_OPTIONS).toHaveLength(9);
    expect(KIND_OPTIONS.map((o) => o.value)).toContain("tag_health");
  });
});

describe("statusLabel", () => {
  it("traduce los cinco estados del motor", () => {
    expect(statusLabel("preview")).toBe("Propuesto");
    expect(statusLabel("applied")).toBe("Aplicado");
    expect(statusLabel("failed")).toBe("Fallido");
    expect(statusLabel("undone")).toBe("Deshecho");
    expect(statusLabel("expired")).toBe("Expirado");
  });

  it("muestra un estado desconocido tal cual", () => {
    expect(statusLabel("raro")).toBe("raro");
  });

  it("expone los 5 estados como opciones de filtro", () => {
    expect(STATUS_OPTIONS).toHaveLength(5);
  });
});

describe("canUndoPlan", () => {
  it("solo los planes aplicados se pueden deshacer", () => {
    expect(canUndoPlan("applied")).toBe(true);
    expect(canUndoPlan("preview")).toBe(false);
    expect(canUndoPlan("failed")).toBe(false);
    expect(canUndoPlan("undone")).toBe(false);
    expect(canUndoPlan("expired")).toBe(false);
  });
});

describe("statusTone", () => {
  it("mapea estados a tonos del sistema visual", () => {
    expect(statusTone("applied")).toBe("ok");
    expect(statusTone("preview")).toBe("warn");
    expect(statusTone("failed")).toBe("bad");
    expect(statusTone("undone")).toBe("muted");
    expect(statusTone("expired")).toBe("muted");
  });
});

describe("PAGE_SIZE", () => {
  it("la paginación es de 50 (spec §3.3)", () => {
    expect(PAGE_SIZE).toBe(50);
  });
});
