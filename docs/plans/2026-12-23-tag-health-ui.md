# Plan: Salud de tags — shell Tauri + UI (lote F)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Exponer el núcleo de salud de tags (lotes A–E, 114 tests verdes) en la app de escritorio Tauri: comandos `audit_*`, API TS, y una tarjeta «Salud de tags» dentro de la vista Salud con filtros, diff visual, flujo proponer→previsualizar→confirmar→aplicar, ignorar con motivo, y audit profundo pausable con progreso en vivo.

**Architecture:** El núcleo (`TagAudit`) ya existe y está probado en `soulcrate-library`. Este lote solo añade la capa de presentación: `UiState` gana `audit: Arc<TagAudit>` y un cancel token para el deep audit; los comandos Tauri delegan 1:1 en el núcleo; el bus de eventos ya reenvía todo al frontend (`soulcrate-event`), así que `AuditProgress` llega sin código nuevo de transporte. La UI vive en `HealthView.svelte` como tarjeta nueva, reutilizando los raíles de seguridad existentes (modo escritura por raíz, undo, backups).

**Tech Stack:** Rust (Tauri v2, tokio-util `CancellationToken`), Svelte 5 (runas `$state`/`$props`/`$derived`, `onMount`), TypeScript estricto (`bun run check`), vitest (nuevo, solo lógica pura), bun.

## Entorno de ejecución (LEER PRIMERO)

- **Este lote se ejecuta en C0nr4D (PC de Miguel, Arch/Omarchy), NO en la Pi.** La Pi no tiene webkit2gtk y no puede compilar `soulcrate-ui`.
- El clon del PC está en `e0f3f3b` (desactualizado). Antes de empezar, transportar los commits de la Pi **sin pasar por GitHub**:
  ```bash
  cd ~/proyectos/soulcrate
  git status --short          # debe estar limpio; si hay cambios locales, parar y consultar
  git remote add pi caraveliko@192.168.1.166:proyectos/soulcrate
  git fetch pi main
  git merge --ff-only pi/main
  git log --oneline -3        # debe verse 499029a (docs) y acaa6fa (E4)
  ```
- Toolchain del PC: rust estándar (`~/.cargo/env`), bun instalado. En `crates/ui`: `bun install` antes de los gates de frontend.
- **Biblioteca sagrada:** el smoke test de escritura se hace SOLO sobre una raíz de prueba con un fichero copiado, con modo escritura activado explícitamente, y verificando backup + undo. Nunca sobre la biblioteca real sin aprobación de Miguel.
- No tocar `daemon`, ni los crates `core`/`db`/`library` (salvo que un gate revele un bug real: parar y consultar).
- No debilitar lints: `unsafe_code = forbid`, clippy pedantic, `unwrap_used`/`expect_used` deny también en tests nuevos (patrón `Result` + `?`). En comandos Tauri, el patrón existente es `Result<T, String>` con `.map_err(|e| e.to_string())`.

## Decisiones de diseño (refinamientos sobre el spec §5, documentados)

1. **Ubicación: tarjeta dentro de `HealthView.svelte`, no vista nueva en el nav.** El spec §5 decía «vista nueva junto al TagEditor», pero la exploración muestra que `HealthView` («Salud de la biblioteca») ya concentra seguridad, modo escritura por raíz, historial de planes y undo. Una vista separada duplicaría esos raíles y alejaría el botón de escribir del control que lo gobierna. La tarjeta nueva va justo antes de `HealthSafetyCard`.
2. **API solo-Tauri.** `api/audit.ts` lanza error fuera de Tauri en vez de duplicar cada función con un `fetch` al daemon. Dirección desktop-only aprobada por Miguel; el daemon no tendrá endpoints de audit. Desviación consciente de la convención dual-path de `api/tags.ts`.
3. **Agrupación por regla, no por álbum, en v1.** Las incidencias de pista (`entity_kind=track`) no llevan `album_id` en su evidence; agrupar por álbum exigiría un join nuevo en backend o cargar todas las pistas. Se agrupa por `rule_id` con etiquetas en español y filtros severidad/estado/regla. La agrupación por álbum queda para un lote posterior si Miguel la pide.
4. **Sin comando de undo nuevo.** `apply_fix` devuelve el `plan_id` dentro del `BatchTagApplyReport`/flujo existente; el undo ya está en la tarjeta Seguridad (`undoMutationPlan`). No se duplica.
5. **vitest solo para lógica pura.** El frontend tenía 0 tests (defecto nº7 del informe). Se añade vitest con tests de `health/tagHealth.ts` (parseo de evidence, filtros, conteos, etiquetas). Los componentes Svelte se verifican con `tsc` + smoke manual; testing de componentes queda fuera de alcance.

## Firmas verificadas en el repo (manda el repo, no este plan)

| Pieza | Firma real |
|---|---|
| Constructor | `TagAudit::new(repo: Arc<dyn AuditRepository>, tag_editor: Arc<TagEditorService>, metadata: Arc<dyn MetadataStore>, events: Arc<EventBus>)` |
| Instant | `run_instant(&self) -> CoreResult<AuditRun>` |
| Deep | `run_deep(&self, root_path: Option<&str>, cursor: Option<AuditDeepCursor>, cancel: CancellationToken, batch_size: u32) -> CoreResult<AuditRun>` — con `cursor=None` reanuda solo desde `latest_deep_cursor()` |
| Proponer | `propose_fix(&self, issue_ids: &[Uuid]) -> CoreResult<Uuid>` |
| Previsualizar | `preview_fix(&self, proposal_id: Uuid) -> CoreResult<BatchTagPreview>` |
| Aplicar | `apply_fix(&self, proposal_id: Uuid) -> CoreResult<BatchTagApplyReport>` |
| Estado issue | `AuditRepository::set_issue_status(id: Uuid, status: IssueStatus, reason: Option<&str>) -> CoreResult<()>` |
| Listar | `AuditRepository::list_issues(&AuditIssueFilter) -> CoreResult<Vec<TagIssue>>` |
| Tipos TS existentes | `BatchTagPreview {plan_id, file_count, items:[{file_path, changes:[{field, before, after}], warning}]}`, `BatchTagApplyReport {updated_files, reindexed_dirs, errors}` en `types/tags.ts` |
| Evento | `AppEvent` TS es genérico `{type: string, payload: Record<string, unknown>}` (`types/library.ts:15`): NO hay que tocarlo; el frontend filtra `ev.type === "AuditProgress"` |
| Serde | enums `snake_case` (`critical/warning/info`, `open/ignored/resolved`, `track/album`, `instant/deep`); structs con campos snake_case; `AppEvent` con `#[serde(tag="type", content="payload")]` |
| Args Tauri | JS envía camelCase (`rootPath`), Rust recibe snake_case (`root_path`): conversión automática de Tauri v2 (patrón verificado en `tags_inspect`/`filePaths`) |
| Cancel | `tokio_util::sync::CancellationToken`; `tokio-util` YA está en `crates/ui/src-tauri/Cargo.toml` |
| Design tokens CSS | `--bg-surface`, `--bg-elevated`, `--border-subtle`, `--border-strong`, `--accent`, `--accent-soft`, `--text-primary`, `--text-secondary`, `--text-muted`, `--ok`, `--radius-md`, `--radius-sm` |

---

### Task F1: Shell Rust — `UiState.audit`, comandos `audit_*`, registro

**Files:**
- Create: `crates/ui/src-tauri/src/commands/audit.rs`
- Modify: `crates/ui/src-tauri/src/commands/mod.rs` (añadir `pub(crate) mod audit;`)
- Modify: `crates/ui/src-tauri/src/lib.rs` (imports, `UiState`, setup, `invoke_handler`)

- [ ] **Step 1: Crear `commands/audit.rs` completo**

```rust
//! Comandos Tauri del audit de salud de tags (lote F).
//! Delegan 1:1 en `TagAudit` (núcleo probado en lotes A–E).

use soulcrate_core::{
    AuditIssueFilter, AuditRun, BatchTagApplyReport, BatchTagPreview, IssueStatus, TagIssue,
};
use std::sync::Arc;
use tauri::State;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::UiState;

#[tauri::command]
pub(crate) async fn audit_run_instant(state: State<'_, UiState>) -> Result<AuditRun, String> {
    state.audit.run_instant().await.map_err(|e| e.to_string())
}

/// Lanza el audit profundo y espera a que termine (o se pause).
/// El progreso llega al frontend por el evento `AuditProgress`; la pausa
/// se pide con `audit_pause_deep`, que cancela el token y hace que esta
/// invocación resuelva con el run parcial (cursor persistido en BD).
#[tauri::command]
pub(crate) async fn audit_run_deep(
    state: State<'_, UiState>,
    root_path: Option<String>,
    batch_size: Option<u32>,
) -> Result<AuditRun, String> {
    let cancel = CancellationToken::new();
    {
        let mut guard = state.deep_cancel.lock().await;
        if guard.is_some() {
            return Err("ya hay un audit profundo en curso".to_string());
        }
        *guard = Some(cancel.clone());
    }
    let result = state
        .audit
        .run_deep(
            root_path.as_deref(),
            None,
            cancel,
            batch_size.unwrap_or(64),
        )
        .await;
    *state.deep_cancel.lock().await = None;
    result.map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn audit_pause_deep(state: State<'_, UiState>) -> Result<bool, String> {
    let guard = state.deep_cancel.lock().await;
    Ok(match guard.as_ref() {
        Some(cancel) => {
            cancel.cancel();
            true
        }
        None => false,
    })
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) async fn audit_list_issues(
    state: State<'_, UiState>,
    filter: AuditIssueFilter,
) -> Result<Vec<TagIssue>, String> {
    state.audit.list_issues(&filter).await.map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) async fn audit_set_issue_status(
    state: State<'_, UiState>,
    id: Uuid,
    status: IssueStatus,
    reason: Option<String>,
) -> Result<(), String> {
    state
        .audit
        .set_issue_status(id, status, reason.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub(crate) async fn audit_propose_fix(
    state: State<'_, UiState>,
    issue_ids: Vec<Uuid>,
) -> Result<Uuid, String> {
    state
        .audit
        .propose_fix(&issue_ids)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn audit_preview_fix(
    state: State<'_, UiState>,
    proposal_id: Uuid,
) -> Result<BatchTagPreview, String> {
    state
        .audit
        .preview_fix(proposal_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn audit_apply_fix(
    state: State<'_, UiState>,
    proposal_id: Uuid,
) -> Result<BatchTagApplyReport, String> {
    state
        .audit
        .apply_fix(proposal_id)
        .await
        .map_err(|e| e.to_string())
}
```

NOTA (verificado en el repo: estos métodos NO existen aún en `TagAudit`): añadir en `crates/library/src/audit/mod.rs` dos delegaciones públicas mínimas — es lo único que este lote toca en `library`:

```rust
/// Listado de incidencias para la UI (lote F).
pub async fn list_issues(&self, filter: &AuditIssueFilter) -> CoreResult<Vec<TagIssue>> {
    self.repo.list_issues(filter).await
}

/// Cambio manual de estado (ignorar/resolver) para la UI (lote F).
pub async fn set_issue_status(
    &self,
    id: Uuid,
    status: IssueStatus,
    reason: Option<&str>,
) -> CoreResult<()> {
    self.repo.set_issue_status(id, status, reason).await
}
```

Esto es lo único que puede tocar `library` en este lote. Al añadirlo, correr también `cargo test -p soulcrate-library` (los 114 tests del núcleo deben seguir verdes) antes de commitear.

- [ ] **Step 2: `commands/mod.rs`** — añadir `pub(crate) mod audit;` junto a los demás módulos.

- [ ] **Step 3: `lib.rs` — imports y `UiState`**

En el bloque `use soulcrate_library::{...}` añadir `TagAudit`. Añadir import de tokio:
```rust
use tokio::sync::Mutex;
```
En `pub struct UiState` añadir dos campos:
```rust
    pub audit: Arc<TagAudit>,
    pub deep_cancel: Arc<Mutex<Option<CancellationToken>>>,
```
(y el import `use tokio_util::sync::CancellationToken;`).

- [ ] **Step 4: `lib.rs` — setup**

Justo después de la creación de `tag_editor` (línea ~143, ANTES de que `metadata` se mueva al `AutoTagger`), insertar:
```rust
            let audit_repo: Arc<dyn soulcrate_core::AuditRepository> = Arc::new(db.clone());
            let audit = Arc::new(TagAudit::new(
                audit_repo,
                tag_editor.clone(),
                metadata.clone(),
                Arc::new(bus.clone()),
            ));
```
En `app.manage(UiState { ... })` añadir:
```rust
                audit,
                deep_cancel: Arc::new(Mutex::new(None)),
```

- [ ] **Step 5: `lib.rs` — invoke_handler**

Añadir al final de la lista `tauri::generate_handler![...]`:
```rust
            commands::audit::audit_run_instant,
            commands::audit::audit_run_deep,
            commands::audit::audit_pause_deep,
            commands::audit::audit_list_issues,
            commands::audit::audit_set_issue_status,
            commands::audit::audit_propose_fix,
            commands::audit::audit_preview_fix,
            commands::audit::audit_apply_fix,
```

- [ ] **Step 6: Gates Rust (en el PC)**

```bash
cd ~/proyectos/soulcrate
cargo fmt -p soulcrate-ui --check
cargo clippy -p soulcrate-ui --all-targets -- -D warnings
cargo check --workspace
```
Esperado: los tres limpios. Si clippy marca `await_holding_lock` en `audit_pause_deep`, el guard no cruza ningún await (solo `cancel.cancel()` síncrono): no debería; si aparece, reestructurar soltando el guard antes de cancelar.

- [ ] **Step 7: Commit**

```bash
git add crates/ui/src-tauri/src/commands/audit.rs crates/ui/src-tauri/src/commands/mod.rs crates/ui/src-tauri/src/lib.rs crates/library/src/audit/mod.rs
git commit -m "feat(ui): comandos Tauri del audit de salud de tags (instant, deep pausable, issues, propose/preview/apply)"
```
(Incluye las delegaciones públicas de `TagAudit`; verificar antes `cargo test -p soulcrate-library`.)

---

### Task F2: Tipos TS + API solo-Tauri

**Files:**
- Create: `crates/ui/src/lib/types/audit.ts`
- Modify: `crates/ui/src/lib/types.ts` (re-export)
- Create: `crates/ui/src/lib/api/audit.ts`

- [ ] **Step 1: `types/audit.ts`** (camelCase NO: los campos van en snake_case, espejo exacto del serde Rust)

```ts
export type AuditSeverity = "critical" | "warning" | "info";
export type IssueStatus = "open" | "ignored" | "resolved";
export type EntityKind = "track" | "album";
export type AuditMode = "instant" | "deep";

export interface TagIssue {
  id: string;
  fingerprint: string;
  rule_id: string;
  severity: AuditSeverity;
  entity_kind: EntityKind;
  entity_id: string;
  evidence_json: string;
  status: IssueStatus;
  ignore_reason: string | null;
  detected_at: string;
  resolved_at: string | null;
}

export interface AuditRun {
  id: string;
  mode: AuditMode;
  started_at: string;
  finished_at: string | null;
  cursor_json: string | null;
  files_read: number;
  errors_json: string;
  issues_found: number;
}

export interface AuditIssueFilter {
  severity: AuditSeverity | null;
  status: IssueStatus | null;
  album_id: string | null;
  limit: number;
  offset: number;
}

export interface AuditProgressPayload {
  run_id: string;
  processed: number;
  total: number;
  issues_found: number;
}
```

- [ ] **Step 2: `types.ts`** — añadir `export * from "./types/audit";` (orden alfabético: tras `./types/tags` no, tras converter/discogs… la lista existente es alfabética; insertar `audit` en primera posición).

- [ ] **Step 3: `api/audit.ts`**

```ts
import type {
  AuditIssueFilter,
  AuditRun,
  BatchTagApplyReport,
  BatchTagPreview,
  IssueStatus,
  TagIssue,
} from "../types";
import { isTauri, tauriInvoke } from "./transport";

// Salud de tags es solo-desktop (dirección desktop-only aprobada):
// no hay endpoints de audit en el daemon.
function requireTauri(): void {
  if (!isTauri()) {
    throw new Error("La salud de tags solo está disponible en la app de escritorio");
  }
}

export async function runInstantAudit(): Promise<AuditRun> {
  requireTauri();
  return tauriInvoke<AuditRun>("audit_run_instant");
}

export async function runDeepAudit(
  rootPath?: string,
  batchSize?: number,
): Promise<AuditRun> {
  requireTauri();
  return tauriInvoke<AuditRun>("audit_run_deep", { rootPath, batchSize });
}

export async function pauseDeepAudit(): Promise<boolean> {
  requireTauri();
  return tauriInvoke<boolean>("audit_pause_deep");
}

export async function listTagIssues(filter: AuditIssueFilter): Promise<TagIssue[]> {
  requireTauri();
  return tauriInvoke<TagIssue[]>("audit_list_issues", { filter });
}

export async function setTagIssueStatus(
  id: string,
  status: IssueStatus,
  reason?: string,
): Promise<void> {
  requireTauri();
  return tauriInvoke<void>("audit_set_issue_status", { id, status, reason });
}

export async function proposeTagFix(issueIds: string[]): Promise<string> {
  requireTauri();
  return tauriInvoke<string>("audit_propose_fix", { issueIds });
}

export async function previewTagFix(proposalId: string): Promise<BatchTagPreview> {
  requireTauri();
  return tauriInvoke<BatchTagPreview>("audit_preview_fix", { proposalId });
}

export async function applyTagFix(proposalId: string): Promise<BatchTagApplyReport> {
  requireTauri();
  return tauriInvoke<BatchTagApplyReport>("audit_apply_fix", { proposalId });
}
```

- [ ] **Step 4: Gate TS**

```bash
cd crates/ui && bun run check
```
Esperado: sin errores.

- [ ] **Step 5: Commit**

```bash
git add crates/ui/src/lib/types/audit.ts crates/ui/src/lib/types.ts crates/ui/src/lib/api/audit.ts
git commit -m "feat(ui): tipos y API solo-Tauri del audit de salud de tags"
```

---

### Task F3: vitest + helpers puros con tests (TDD)

**Files:**
- Modify: `crates/ui/package.json` (devDep vitest + script `test`)
- Create: `crates/ui/vitest.config.ts`
- Create: `crates/ui/src/lib/health/tagHealth.ts`
- Test: `crates/ui/src/lib/health/tagHealth.test.ts`

- [ ] **Step 1: Instalar vitest y añadir script**

```bash
cd crates/ui && bun add -D vitest
```
En `package.json`, dentro de `"scripts"`, añadir: `"test": "vitest run"`.

- [ ] **Step 2: `vitest.config.ts`**

```ts
import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
```

- [ ] **Step 3: Escribir los tests ANTES que la implementación** (`tagHealth.test.ts`)

```ts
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
```

- [ ] **Step 4: Correr tests y verificar que FALLAN** (módulo inexistente)

```bash
cd crates/ui && bun run test
```
Esperado: FAIL por import no resuelto de `./tagHealth`.

- [ ] **Step 5: Implementar `tagHealth.ts`**

```ts
import type { AuditSeverity, IssueStatus, TagIssue } from "../types";

export const RULE_LABELS: Record<string, string> = {
  R01: "Identidad o placeholder sospechoso",
  R02: "Año ausente o inválido",
  R03: "Carátula ausente",
  R04: "Numeración de pistas incompleta",
  R05: "Artista de álbum ausente",
  R06: "Álbum duplicado entre raíces",
  R07: "Duración desviada",
  R08: "Espacios basura",
  R09: "Texto sucio en fichero",
  R10: "Duplicado por clave normalizada",
};

export const SEVERITY_LABELS: Record<AuditSeverity, string> = {
  critical: "Crítica",
  warning: "Aviso",
  info: "Informativa",
};

export const STATUS_LABELS: Record<IssueStatus, string> = {
  open: "Abierta",
  ignored: "Ignorada",
  resolved: "Resuelta",
};

export function ruleLabel(ruleId: string): string {
  return RULE_LABELS[ruleId] ?? ruleId;
}

export function parseEvidence(issue: TagIssue): Record<string, unknown> {
  try {
    const parsed: unknown = JSON.parse(issue.evidence_json);
    if (parsed !== null && typeof parsed === "object" && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
    return {};
  } catch {
    return {};
  }
}

export function countBySeverity(issues: TagIssue[]): Record<AuditSeverity, number> {
  const counts: Record<AuditSeverity, number> = { critical: 0, warning: 0, info: 0 };
  for (const issue of issues) {
    counts[issue.severity] += 1;
  }
  return counts;
}

export interface IssueFilter {
  severity?: AuditSeverity;
  status?: IssueStatus;
  ruleId?: string;
}

export function filterIssues(issues: TagIssue[], filter: IssueFilter): TagIssue[] {
  return issues.filter(
    (issue) =>
      (filter.severity === undefined || issue.severity === filter.severity) &&
      (filter.status === undefined || issue.status === filter.status) &&
      (filter.ruleId === undefined || issue.rule_id === filter.ruleId),
  );
}

export function evidenceSummary(issue: TagIssue): string {
  const evidence = parseEvidence(issue);
  for (const key of ["summary", "title", "album", "file_path", "field"]) {
    const value = evidence[key];
    if (typeof value === "string" && value.length > 0) {
      return value;
    }
  }
  return issue.entity_id;
}
```

- [ ] **Step 6: Correr tests y verificar que PASAN**

```bash
cd crates/ui && bun run test && bun run check
```
Esperado: todos los tests verdes, tsc limpio.

- [ ] **Step 7: Commit**

```bash
git add crates/ui/package.json crates/ui/bun.lock crates/ui/vitest.config.ts crates/ui/src/lib/health/tagHealth.ts crates/ui/src/lib/health/tagHealth.test.ts
git commit -m "test(ui): vitest + helpers puros de salud de tags con TDD (evidence, filtros, conteos, etiquetas)"
```

---

### Task F4: Modal de diff (`TagHealthDiffModal.svelte`)

**Files:**
- Create: `crates/ui/src/lib/health/TagHealthDiffModal.svelte`

- [ ] **Step 1: Componente completo** (Svelte 5 runas, tokens de `app.css`)

```svelte
<script lang="ts">
  import type { BatchTagPreview } from "../types";

  interface Props {
    preview: BatchTagPreview;
    busy: boolean;
    onConfirm: () => void | Promise<void>;
    onCancel: () => void;
  }

  let { preview, busy, onConfirm, onCancel }: Props = $props();
</script>

<div class="modal-backdrop" role="presentation" onclick={onCancel}>
  <div
    class="modal"
    role="dialog"
    aria-modal="true"
    aria-label="Previsualización de correcciones"
    onclick={(e) => e.stopPropagation()}
  >
    <header class="modal-head">
      <h3>Correcciones propuestas</h3>
      <p class="modal-sub">
        {preview.file_count} fichero{preview.file_count === 1 ? "" : "s"} · cada escritura crea antes
        un respaldo local verificable
      </p>
    </header>
    <div class="modal-body">
      {#each preview.items as item (item.file_path)}
        <section class="file-block">
          <p class="file-path" title={item.file_path}>{item.file_path}</p>
          {#if item.warning}
            <p class="file-warning">{item.warning}</p>
          {/if}
          <table class="diff-table">
            <thead>
              <tr><th>Campo</th><th>Antes</th><th>Después</th></tr>
            </thead>
            <tbody>
              {#each item.changes as change (change.field)}
                <tr>
                  <td class="field">{change.field}</td>
                  <td class="before">{change.before ?? "—"}</td>
                  <td class="after">{change.after ?? "—"}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </section>
      {/each}
    </div>
    <footer class="modal-foot">
      <button type="button" class="secondary" onclick={onCancel} disabled={busy}>Cancelar</button>
      <button type="button" class="primary" onclick={() => void onConfirm()} disabled={busy}>
        {busy ? "Aplicando…" : "Aplicar correcciones"}
      </button>
    </footer>
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 60;
  }
  .modal {
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    width: min(760px, 92vw);
    max-height: 84vh;
    display: flex;
    flex-direction: column;
  }
  .modal-head { padding: 1rem 1.25rem 0.5rem; }
  .modal-head h3 { margin: 0; color: var(--text-primary); }
  .modal-sub { margin: 0.25rem 0 0; color: var(--text-secondary); font-size: 0.85rem; }
  .modal-body { overflow-y: auto; padding: 0.5rem 1.25rem; }
  .file-block { margin-bottom: 1rem; }
  .file-path {
    font-size: 0.8rem;
    color: var(--text-secondary);
    word-break: break-all;
    margin: 0 0 0.35rem;
  }
  .file-warning { color: var(--accent); font-size: 0.8rem; margin: 0 0 0.35rem; }
  .diff-table { width: 100%; border-collapse: collapse; font-size: 0.85rem; }
  .diff-table th {
    text-align: left;
    color: var(--text-muted);
    font-weight: 500;
    border-bottom: 1px solid var(--border-subtle);
    padding: 0.25rem 0.5rem;
  }
  .diff-table td { padding: 0.3rem 0.5rem; border-bottom: 1px solid var(--border-subtle); }
  .field { color: var(--text-secondary); white-space: nowrap; }
  .before { color: var(--text-muted); }
  .after { color: var(--ok); }
  .modal-foot {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
    padding: 0.75rem 1.25rem 1rem;
  }
</style>
```

- [ ] **Step 2: Gate TS** — `cd crates/ui && bun run check` limpio.

- [ ] **Step 3: Commit**

```bash
git add crates/ui/src/lib/health/TagHealthDiffModal.svelte
git commit -m "feat(ui): modal de diff para correcciones de salud de tags"
```

---

### Task F5: Tarjeta «Salud de tags» (`TagHealthCard.svelte`)

**Files:**
- Create: `crates/ui/src/lib/health/TagHealthCard.svelte`

Comportamiento:
- Botones «Audit instantáneo» y «Audit profundo» (selector de raíz opcional + «Pausar» mientras corre).
- Progreso del deep en vivo vía `subscribeEvents` filtrando `type === "AuditProgress"`.
- Contadores por severidad; filtros severidad/estado/regla; lista agrupada por regla.
- Selección múltiple → «Proponer corrección» → modal diff → `confirmDialog` → aplicar → mensaje con resultado y avisos → recargar.
- Ignorar con motivo (input inline, sin `window.prompt` que no es fiable en webview Tauri).
- Banner si ninguna raíz tiene `write_enabled`: las correcciones no se podrán aplicar hasta activarlo en la tarjeta Seguridad.
- Banner de errores de aplicación/restauración visible (el núcleo restaura solo; la UI lo enseña).

- [ ] **Step 1: Componente completo**

```svelte
<script lang="ts">
  import { onMount } from "svelte";
  import { confirmDialog } from "../confirm";
  import { subscribeEvents } from "../api/events";
  import {
    applyTagFix,
    listTagIssues,
    pauseDeepAudit,
    previewTagFix,
    proposeTagFix,
    runDeepAudit,
    runInstantAudit,
    setTagIssueStatus,
  } from "../api/audit";
  import type {
    AuditIssueFilter,
    AuditProgressPayload,
    AuditSeverity,
    BatchTagPreview,
    IssueStatus,
    LibraryRoot,
    TagIssue,
  } from "../types";
  import {
    RULE_LABELS,
    SEVERITY_LABELS,
    STATUS_LABELS,
    countBySeverity,
    evidenceSummary,
    filterIssues,
    ruleLabel,
  } from "./tagHealth";
  import TagHealthDiffModal from "./TagHealthDiffModal.svelte";

  interface Props {
    libraryRoots: LibraryRoot[];
  }

  let { libraryRoots }: Props = $props();

  let issues = $state<TagIssue[]>([]);
  let loading = $state(false);
  let error = $state("");
  let message = $state("");

  let severityFilter = $state<"all" | AuditSeverity>("all");
  let statusFilter = $state<"all" | IssueStatus>("open");
  let ruleFilter = $state<string>("all");

  let instantBusy = $state(false);
  let deepRunning = $state(false);
  let deepRoot = $state("");
  let deepProgress = $state<AuditProgressPayload | null>(null);

  let selected = $state<Set<string>>(new Set());
  let proposeBusy = $state(false);
  let preview = $state<BatchTagPreview | null>(null);
  let currentProposal = $state<string | null>(null);
  let applyBusy = $state(false);

  let ignoringId = $state<string | null>(null);
  let ignoreReason = $state("");

  let visible = $derived(
    filterIssues(issues, {
      severity: severityFilter === "all" ? undefined : severityFilter,
      status: statusFilter === "all" ? undefined : statusFilter,
      ruleId: ruleFilter === "all" ? undefined : ruleFilter,
    }),
  );
  let grouped = $derived.by(() => {
    const map = new Map<string, TagIssue[]>();
    for (const issue of visible) {
      const list = map.get(issue.rule_id) ?? [];
      list.push(issue);
      map.set(issue.rule_id, list);
    }
    return [...map.entries()].sort(([a], [b]) => a.localeCompare(b));
  });
  let counts = $derived(countBySeverity(issues));
  let writeAvailable = $derived(libraryRoots.some((root) => root.write_enabled));
  let ruleOptions = $derived([...new Set(issues.map((issue) => issue.rule_id))].sort());

  async function loadIssues() {
    loading = true;
    error = "";
    try {
      const filter: AuditIssueFilter = {
        severity: null,
        status: null,
        album_id: null,
        limit: 1000,
        offset: 0,
      };
      issues = await listTagIssues(filter);
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  async function runInstant() {
    instantBusy = true;
    error = "";
    message = "";
    try {
      const run = await runInstantAudit();
      message = `Audit instantáneo: ${run.issues_found} incidencias encontradas.`;
      await loadIssues();
    } catch (e) {
      error = String(e);
    } finally {
      instantBusy = false;
    }
  }

  async function runDeep() {
    deepRunning = true;
    deepProgress = null;
    error = "";
    message = "";
    try {
      const run = await runDeepAudit(deepRoot || undefined);
      message = `Audit profundo: ${run.files_read} ficheros leídos, ${run.issues_found} incidencias.`;
      await loadIssues();
    } catch (e) {
      error = String(e);
    } finally {
      deepRunning = false;
    }
  }

  async function pauseDeep() {
    try {
      await pauseDeepAudit();
    } catch (e) {
      error = String(e);
    }
  }

  function toggleSelected(id: string) {
    const next = new Set(selected);
    if (next.has(id)) {
      next.delete(id);
    } else {
      next.add(id);
    }
    selected = next;
  }

  async function proposeSelected() {
    if (selected.size === 0) return;
    proposeBusy = true;
    error = "";
    try {
      const proposalId = await proposeTagFix([...selected]);
      preview = await previewTagFix(proposalId);
      currentProposal = proposalId;
    } catch (e) {
      error = String(e);
    } finally {
      proposeBusy = false;
    }
  }

  async function confirmApply() {
    if (!currentProposal || !preview) return;
    const ok = await confirmDialog({
      title: "Aplicar correcciones de tags",
      message: `Se escribirán ${preview.file_count} ficheros. Cada escritura crea antes un respaldo local y se verifica releyendo el fichero; si algo no coincide, se restaura solo.`,
      confirmLabel: "Aplicar",
      danger: true,
    });
    if (!ok) return;
    applyBusy = true;
    error = "";
    try {
      const report = await applyTagFix(currentProposal);
      message =
        `${report.updated_files} ficheros actualizados.` +
        (report.errors.length > 0 ? ` Avisos: ${report.errors.join(" · ")}` : "");
      preview = null;
      currentProposal = null;
      selected = new Set();
      await loadIssues();
    } catch (e) {
      error = String(e);
    } finally {
      applyBusy = false;
    }
  }

  function cancelPreview() {
    preview = null;
    currentProposal = null;
  }

  async function confirmIgnore() {
    if (!ignoringId) return;
    error = "";
    try {
      await setTagIssueStatus(ignoringId, "ignored", ignoreReason || undefined);
      ignoringId = null;
      ignoreReason = "";
      await loadIssues();
    } catch (e) {
      error = String(e);
    }
  }

  onMount(() => {
    void loadIssues();
    let unlisten: (() => void) | undefined;
    void subscribeEvents((ev) => {
      if (ev.type === "AuditProgress") {
        deepProgress = ev.payload as unknown as AuditProgressPayload;
      }
    }).then((un) => {
      unlisten = un;
    });
    return () => unlisten?.();
  });
</script>

<section class="tag-health-card" aria-label="Salud de tags">
  <header class="card-head">
    <div>
      <h3 class="card-title">Salud de tags</h3>
      <p class="card-sub">
        Detecta y corrige etiquetas mal puestas. Nada se escribe sin tu aprobación explícita.
      </p>
    </div>
    <div class="head-actions">
      <button type="button" class="secondary" onclick={() => void runInstant()} disabled={instantBusy || deepRunning}>
        {instantBusy ? "Auditando…" : "Audit instantáneo"}
      </button>
      {#if deepRunning}
        <button type="button" class="secondary" onclick={() => void pauseDeep()}>Pausar profundo</button>
      {:else}
        <select class="root-select" bind:value={deepRoot} aria-label="Raíz del audit profundo">
          <option value="">Toda la biblioteca</option>
          {#each libraryRoots as root (root.root_path)}
            <option value={root.root_path}>{root.label ?? root.root_path}</option>
          {/each}
        </select>
        <button type="button" class="secondary" onclick={() => void runDeep()}>Audit profundo</button>
      {/if}
    </div>
  </header>

  {#if !writeAvailable}
    <p class="notice warn">
      Ninguna raíz tiene modo escritura activo. Puedes auditar y previsualizar, pero para aplicar
      correcciones activa el modo escritura en la tarjeta «Seguridad» de esta vista.
    </p>
  {/if}

  {#if deepRunning && deepProgress}
    <p class="progress" role="status">
      Profundo: {deepProgress.processed} / {deepProgress.total} ficheros ·
      {deepProgress.issues_found} incidencias
    </p>
  {:else if deepRunning}
    <p class="progress" role="status">Profundo: preparando…</p>
  {/if}

  {#if error}<p class="notice error">{error}</p>{/if}
  {#if message}<p class="notice ok">{message}</p>{/if}

  <div class="filters">
    <span class="counts">
      <span class="count critical">{counts.critical} críticas</span>
      <span class="count warning">{counts.warning} avisos</span>
      <span class="count info">{counts.info} informativas</span>
    </span>
    <select bind:value={severityFilter} aria-label="Filtrar por severidad">
      <option value="all">Toda severidad</option>
      <option value="critical">Crítica</option>
      <option value="warning">Aviso</option>
      <option value="info">Informativa</option>
    </select>
    <select bind:value={statusFilter} aria-label="Filtrar por estado">
      <option value="all">Todo estado</option>
      <option value="open">Abiertas</option>
      <option value="ignored">Ignoradas</option>
      <option value="resolved">Resueltas</option>
    </select>
    <select bind:value={ruleFilter} aria-label="Filtrar por regla">
      <option value="all">Toda regla</option>
      {#each ruleOptions as rule (rule)}
        <option value={rule}>{rule} · {ruleLabel(rule)}</option>
      {/each}
    </select>
    <button
      type="button"
      class="primary"
      onclick={() => void proposeSelected()}
      disabled={selected.size === 0 || proposeBusy || !writeAvailable}
    >
      {proposeBusy ? "Proponiendo…" : `Proponer corrección (${selected.size})`}
    </button>
  </div>

  {#if loading}
    <p class="empty">Cargando incidencias…</p>
  {:else if visible.length === 0}
    <p class="empty">Sin incidencias con estos filtros. Lanza un audit para detectar problemas.</p>
  {:else}
    {#each grouped as [ruleId, group] (ruleId)}
      <details class="rule-group" open={group.length <= 20}>
        <summary>
          <span class="rule-id">{ruleId}</span>
          {ruleLabel(ruleId)}
          <span class="rule-count">{group.length}</span>
        </summary>
        <ul class="issue-list">
          {#each group as issue (issue.id)}
            <li class="issue" class:resolved={issue.status === "resolved"}>
              <input
                type="checkbox"
                checked={selected.has(issue.id)}
                onchange={() => toggleSelected(issue.id)}
                disabled={issue.status !== "open"}
                aria-label={`Seleccionar incidencia ${issue.id}`}
              />
              <span class="sev {issue.severity}">{SEVERITY_LABELS[issue.severity]}</span>
              <span class="entity">{issue.entity_kind === "album" ? "Álbum" : "Pista"}</span>
              <span class="summary" title={issue.evidence_json}>{evidenceSummary(issue)}</span>
              <span class="status">{STATUS_LABELS[issue.status]}</span>
              {#if issue.status === "open"}
                <button type="button" class="link" onclick={() => { ignoringId = issue.id; ignoreReason = ""; }}>
                  Ignorar
                </button>
              {/if}
              {#if ignoringId === issue.id}
                <span class="ignore-row">
                  <input
                    type="text"
                    bind:value={ignoreReason}
                    placeholder="Motivo (opcional)"
                    aria-label="Motivo para ignorar"
                  />
                  <button type="button" class="link" onclick={() => void confirmIgnore()}>Confirmar</button>
                  <button type="button" class="link" onclick={() => { ignoringId = null; }}>Cancelar</button>
                </span>
              {/if}
            </li>
          {/each}
        </ul>
      </details>
    {/each}
  {/if}

  {#if preview}
    <TagHealthDiffModal
      {preview}
      busy={applyBusy}
      onConfirm={confirmApply}
      onCancel={cancelPreview}
    />
  {/if}
</section>

<style>
  .tag-health-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 1rem 1.25rem;
    margin-bottom: 1rem;
  }
  .card-head { display: flex; justify-content: space-between; gap: 1rem; flex-wrap: wrap; }
  .card-title { margin: 0; color: var(--text-primary); }
  .card-sub { margin: 0.25rem 0 0; color: var(--text-secondary); font-size: 0.85rem; }
  .head-actions { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; }
  .root-select { max-width: 220px; }
  .notice { font-size: 0.85rem; padding: 0.5rem 0.75rem; border-radius: var(--radius-sm); margin: 0.75rem 0 0; }
  .notice.warn { background: var(--accent-soft); color: var(--accent); }
  .notice.error { background: rgba(200, 80, 80, 0.12); color: #d99a9a; }
  .notice.ok { background: rgba(147, 184, 157, 0.12); color: var(--ok); }
  .progress { color: var(--text-secondary); font-size: 0.85rem; margin: 0.75rem 0 0; }
  .filters { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; margin-top: 0.9rem; }
  .counts { display: flex; gap: 0.6rem; font-size: 0.8rem; margin-right: auto; }
  .count.critical { color: #d99a9a; }
  .count.warning { color: var(--accent); }
  .count.info { color: var(--text-muted); }
  .empty { color: var(--text-muted); font-size: 0.9rem; margin-top: 0.9rem; }
  .rule-group { margin-top: 0.75rem; border-top: 1px solid var(--border-subtle); padding-top: 0.5rem; }
  .rule-group summary { cursor: pointer; color: var(--text-secondary); font-size: 0.9rem; }
  .rule-id { color: var(--accent); font-weight: 600; margin-right: 0.4rem; }
  .rule-count { color: var(--text-muted); margin-left: 0.4rem; }
  .issue-list { list-style: none; margin: 0.4rem 0 0; padding: 0; }
  .issue { display: flex; gap: 0.5rem; align-items: center; padding: 0.3rem 0; font-size: 0.85rem; flex-wrap: wrap; }
  .issue.resolved { opacity: 0.55; }
  .sev { font-size: 0.72rem; padding: 0.1rem 0.4rem; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); }
  .sev.critical { color: #d99a9a; }
  .sev.warning { color: var(--accent); }
  .sev.info { color: var(--text-muted); }
  .entity { color: var(--text-muted); font-size: 0.75rem; }
  .summary { color: var(--text-primary); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 420px; }
  .status { color: var(--text-muted); font-size: 0.75rem; margin-left: auto; }
  .link { background: none; border: none; color: var(--accent); cursor: pointer; font-size: 0.8rem; padding: 0; }
  .ignore-row { display: flex; gap: 0.4rem; align-items: center; width: 100%; }
  .ignore-row input { flex: 1; max-width: 340px; }
</style>
```

NOTA: `RULE_LABELS` se importa pero puede no usarse directamente en el template (se usa vía `ruleLabel`); si tsc/eslint marca import sin usar, quitarlo del import. Verificar también que `confirmDialog` acepta `danger` (sí, `ConfirmOptions.danger?: boolean`).

- [ ] **Step 2: Gate TS** — `cd crates/ui && bun run check` limpio.

- [ ] **Step 3: Commit**

```bash
git add crates/ui/src/lib/health/TagHealthCard.svelte
git commit -m "feat(ui): tarjeta Salud de tags con filtros, diff, aprobar/ignorar y deep audit pausable con progreso"
```

---

### Task F6: Integración en `HealthView.svelte`

**Files:**
- Modify: `crates/ui/src/lib/HealthView.svelte`

- [ ] **Step 1: Import** — junto a los imports de `./health/…`:

```ts
  import TagHealthCard from "./health/TagHealthCard.svelte";
```

- [ ] **Step 2: Render** — insertar JUSTO ANTES de la sección que renderiza `HealthSafetyCard` (buscar `<HealthSafetyCard` en el template y poner encima):

```svelte
  <TagHealthCard libraryRoots={libraryRoots} />
```

`libraryRoots` ya existe como `$state` en HealthView (línea ~42) y se carga en su flujo de seguridad existente. No añadir cargas nuevas ni tocar el resto de la vista.

- [ ] **Step 3: Gates**

```bash
cd crates/ui && bun run check && bun run test
```

- [ ] **Step 4: Commit**

```bash
git add crates/ui/src/lib/HealthView.svelte
git commit -m "feat(ui): integrar la tarjeta Salud de tags en la vista Salud"
```

---

### Task F7: Gates finales, smoke manual y documentación

**Files:**
- Modify: `docs/specs/2026-12-23-tag-health-audit-design.md` (nota de refinamiento §5)

- [ ] **Step 1: Gates completos (PC)**

```bash
cd ~/proyectos/soulcrate
cargo fmt -p soulcrate-ui --check
cargo clippy -p soulcrate-ui --all-targets -- -D warnings
cargo check --workspace
cargo test -p soulcrate-core -p soulcrate-db -p soulcrate-library   # el núcleo no debe haberse roto
cd crates/ui && bun run check && bun run test
```
Esperado: todo limpio; los 114 tests del núcleo siguen verdes (más los de vitest).

- [ ] **Step 2: Smoke manual con `bunx @tauri-apps/cli dev`** (checklist; requiere ventana en C0nr4D)

1. Vista Salud → aparece la tarjeta «Salud de tags» con el banner de modo escritura si ninguna raíz lo tiene activo.
2. «Audit instantáneo» → mensaje con nº de incidencias y lista agrupada por regla con contadores.
3. Filtros severidad/estado/regla funcionan; selección múltiple habilita «Proponer corrección».
4. Con modo escritura DESACTIVADO: proponer/previsualizar funciona; aplicar está bloqueado (botón deshabilitado + banner).
5. «Audit profundo» sobre una raíz pequeña → progreso en vivo (processed/total) → «Pausar profundo» → el run termina con cursor guardado → relanzar → continúa donde quedó (processed acumulativo).
6. **Escritura sagrada (solo raíz de prueba con un fichero copiado, aprobado por Miguel):** activar modo escritura en esa raíz → seleccionar una incidencia corregible (R08 espacios) → proponer → diff correcto → confirmar → aplicar → mensaje de éxito → verificar que existe backup en `app_data_dir/library_backups` → undo desde la tarjeta Seguridad → el fichero vuelve a su valor original.
7. Ignorar una incidencia con motivo → pasa a estado «ignored» y desaparece del filtro «Abiertas».

- [ ] **Step 3: Nota de refinamiento en el spec §5** — añadir al final de la sección 5:

```markdown
> **Refinamiento de implementación (lote F, 23-dic-2026):** la «vista nueva junto al TagEditor» se implementó como tarjeta «Salud de tags» dentro de la vista Salud existente, para reutilizar sus raíles de seguridad (modo escritura por raíz, undo, backups) en lugar de duplicarlos. La API de audit es solo-Tauri (sin endpoints daemon). La agrupación v1 es por regla con filtros severidad/estado/regla; la agrupación por álbum queda aplazada (el evidence de las incidencias de pista no incluye album_id).
```

- [ ] **Step 4: Commit final**

```bash
git add docs/specs/2026-12-23-tag-health-audit-design.md
git commit -m "docs: refinamiento del spec §5 — Salud de tags como tarjeta en vista Salud, API solo-Tauri"
```

- [ ] **Step 5: Informe** — resumen de commits, gates con cifras reales, resultados del smoke (incluido el paso de escritura sagrada con backup+undo verificado), y desviaciones encontradas. NO hacer push: el push lo decide Miguel.

---

## Fuera de alcance (lotes posteriores)

- Agrupación de incidencias por álbum (requiere join o evidence extendido).
- Endpoints daemon para audit (dirección desktop-only).
- Testing de componentes Svelte (vitest solo cubre lógica pura en este lote).
- Retirada del transporte HTTP/web del frontend (~95 `fetch`): auditoría aparte.
- Fases 2 (Discogs) y 3 (huella acústica) del diseño de salud de tags.

---

## Notas de implementación (24-dic-2026, ejecución vía MCP en C0nr4D)

Desviaciones documentadas según la regla «si el plan contradice el código real,
manda el código»:

1. **Shell Tauri real (`lib.rs`)**: `UiState` usa `db: SqliteDb`,
   `mutations: Arc<MutationManager>` y `TagEditorService::new(metadata, mutations)`
   (no la firma con `library_roots/policy/backup_store` que aparecía en el borrador
   del plan). El `TagAudit` se construye justo después de `tag_editor` y antes de
   `AutoTagger` (que mueve `metadata`), con `metadata.clone()` y `Arc::new(bus.clone())`;
   `app.manage` recibe `audit` y `deep_cancel: Arc<Mutex<Option<CancellationToken>>>`.
2. **Puerta clippy con `--no-deps`**: `cargo clippy -p soulcrate-ui --all-targets -- -D warnings`
   lintea también las dependencias de workspace; `soulcrate-daemon` tiene dos lints
   pedantic preexistentes en `api/settings.rs` (`struct_excessive_bools`,
   `map_unwrap_or`) y este lote no toca el daemon. La puerta del lote es
   `cargo clippy --no-deps -p soulcrate-ui -p soulcrate-library --all-targets -- -D warnings`.
   Los lints del daemon quedan como deuda conocida para un lote de limpieza.
3. **Dos lints preexistentes del crate `ui` corregidos** en `covers.rs` (territorio
   del lote, arreglos mecánicos que preservan comportamiento):
   `map_unwrap_or` → `is_ok_and`, y `bool_to_int_with_if` → `u8::from(...)`.
4. **`TagHealthCard`**: usa el patrón del repo para eventos (`onMount` +
   `subscribeEvents().then(...)` + `onDestroy` con unlisten, como `SoulseekView`),
   no un `onMount` que devuelve una Promise. Añade la prop `refreshSignal`
   (cableada a `report` en `HealthView`) para recargar incidencias cuando la vista
   refresca su informe o sus raíces.
5. **`svelte-check` añadido como devDependency** (antes se invocaba solo vía bunx);
   vitest 5.1.2 instalado; 11 tests de `tagHealth.test.ts` verdes.
6. **Delegaciones en `TagAudit`** (`list_issues`, `set_issue_status`): añadidas como
   único toque al crate `library`; los 114 tests del núcleo siguen verdes tras el cambio.
7. **Deuda preexistente de svelte-check**: 13 errores en `LibraryView.svelte` (variables usadas antes de declarar, comparación sin overlap) y `TagEditor.svelte` (`codec` inexistente en `AudioFileMetadata`, `TagConvertersPanel`/`TagDiscogsPanel` usados sin importar). Ninguno es del lote F; la puerta del lote es «cero errores nuevos en los ficheros del lote» (verificado: svelte-check no señala ningún fichero de F). Quedan para un lote de limpieza del frontend.
