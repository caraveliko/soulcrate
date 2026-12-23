import { describe, expect, it } from "vitest";
import type { TagIssue } from "../types";
import {
  RULE_LABELS,
  countBySeverity,
  filterIssues,
  parseEvidence,
  ruleLabel,
} from "./tagHealth";

function issue(over: Partial<TagIssue> = {}): TagIssue {
  return {
    id: "id-1",
    fingerprint: "fp",
    rule_id: "R01",
    severity: "warning",
    entity_kind: "track",
    entity_id: "e1",
    evidence_json: '{"title":"x"}',
    status: "open",
    ignore_reason: null,
    detected_at: "2026-12-23T00:00:00Z",
    resolved_at: null,
    ...over,
  };
}

describe("parseEvidence", () => {
  it("parsea JSON válido", () => {
    expect(parseEvidence(issue())).toEqual({ title: "x" });
  });
  it("devuelve objeto vacío con JSON roto", () => {
    expect(parseEvidence(issue({ evidence_json: "{roto" }))).toEqual({});
  });
});

describe("ruleLabel", () => {
  it("traduce reglas conocidas", () => {
    expect(ruleLabel("R01")).toBe(RULE_LABELS.R01);
    expect(ruleLabel("R01")).not.toBe("R01");
  });
  it("devuelve el id tal cual si es desconocida", () => {
    expect(ruleLabel("R99")).toBe("R99");
  });
});

describe("countBySeverity", () => {
  it("cuenta por severidad", () => {
    const issues = [
      issue(),
      issue({ severity: "critical" }),
      issue({ severity: "info" }),
      issue({ severity: "info" }),
    ];
    expect(countBySeverity(issues)).toEqual({ critical: 1, warning: 1, info: 2 });
  });
  it("lista vacía → ceros", () => {
    expect(countBySeverity([])).toEqual({ critical: 0, warning: 0, info: 0 });
  });
});

describe("filterIssues", () => {
  const issues = [
    issue({ id: "a", severity: "critical", status: "open", rule_id: "R01" }),
    issue({ id: "b", severity: "info", status: "ignored", rule_id: "R08" }),
    issue({ id: "c", severity: "info", status: "open", rule_id: "R08" }),
  ];
  it("sin filtros devuelve todo", () => {
    expect(filterIssues(issues, {}).map((i) => i.id)).toEqual(["a", "b", "c"]);
  });
  it("filtra por severidad", () => {
    expect(filterIssues(issues, { severity: "info" }).map((i) => i.id)).toEqual(["b", "c"]);
  });
  it("filtra por estado", () => {
    expect(filterIssues(issues, { status: "open" }).map((i) => i.id)).toEqual(["a", "c"]);
  });
  it("filtra por regla", () => {
    expect(filterIssues(issues, { ruleId: "R08" }).map((i) => i.id)).toEqual(["b", "c"]);
  });
  it("combina filtros", () => {
    expect(
      filterIssues(issues, { severity: "info", status: "open", ruleId: "R08" }).map((i) => i.id),
    ).toEqual(["c"]);
  });
});
