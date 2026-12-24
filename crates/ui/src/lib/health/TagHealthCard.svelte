<script lang="ts">
  import { onDestroy, onMount } from "svelte";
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
  import { subscribeEvents } from "../api/events";
  import { confirmDialog } from "../confirm";
  import type {
    AuditProgressPayload,
    AuditRun,
    AuditSeverity,
    BatchTagPreview,
    IssueStatus,
    LibraryRoot,
    TagIssue,
  } from "../types";
  import TagDiffModal from "./TagDiffModal.svelte";
  import {
    SEVERITY_LABELS,
    STATUS_LABELS,
    countBySeverity,
    evidenceSummary,
    filterIssues,
    ruleLabel,
  } from "./tagHealth";

  let {
    libraryRoots,
    refreshSignal,
    onOpenPlan = (_planId: string) => {},
  }: {
    libraryRoots: LibraryRoot[];
    refreshSignal?: unknown;
    onOpenPlan?: (planId: string) => void;
  } = $props();

  let issues = $state<TagIssue[]>([]);
  let loading = $state(false);
  let error = $state("");
  let message = $state("");
  let lastRun = $state<AuditRun | null>(null);
  let lastAppliedPlanId = $state("");

  let severityFilter = $state<AuditSeverity | "">("");
  let statusFilter = $state<IssueStatus | "">("open");
  let ruleFilter = $state("");

  let selected = $state(new Set<string>());
  let preview = $state<BatchTagPreview | null>(null);
  let proposalId = $state<string | null>(null);
  let busy = $state(false);

  let deepRunning = $state(false);
  let deepProgress = $state<AuditProgressPayload | null>(null);
  let deepRoot = $state("");

  const visible = $derived(
    filterIssues(issues, {
      severity: severityFilter === "" ? undefined : severityFilter,
      status: statusFilter === "" ? undefined : statusFilter,
      ruleId: ruleFilter === "" ? undefined : ruleFilter,
    }),
  );
  const counts = $derived(countBySeverity(issues.filter((i) => i.status === "open")));
  const writeEnabled = $derived(libraryRoots.some((root) => root.write_enabled));
  const selectedIssues = $derived(visible.filter((i) => selected.has(i.id)));
  const allVisibleSelected = $derived(
    visible.length > 0 && visible.every((i) => selected.has(i.id)),
  );

  async function load(): Promise<void> {
    loading = true;
    error = "";
    try {
      issues = await listTagIssues({
        severity: null,
        status: null,
        album_id: null,
        limit: 500,
        offset: 0,
      });
      selected = new Set();
    } catch (err) {
      error = String(err);
    } finally {
      loading = false;
    }
  }

  async function instant(): Promise<void> {
    busy = true;
    error = "";
    message = "";
    lastAppliedPlanId = "";
    try {
      lastRun = await runInstantAudit();
      message = `Análisis instantáneo: ${lastRun.issues_found} incidencias nuevas.`;
      await load();
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }

  async function deep(): Promise<void> {
    deepRunning = true;
    deepProgress = null;
    error = "";
    message = "";
    lastAppliedPlanId = "";
    try {
      lastRun = await runDeepAudit(deepRoot === "" ? undefined : deepRoot);
      message = `Análisis profundo: ${lastRun.files_read} ficheros leídos, ${lastRun.issues_found} incidencias nuevas.`;
      await load();
    } catch (err) {
      error = String(err);
    } finally {
      deepRunning = false;
    }
  }

  async function pause(): Promise<void> {
    try {
      await pauseDeepAudit();
    } catch (err) {
      error = String(err);
    }
  }

  function toggle(id: string): void {
    const next = new Set(selected);
    if (next.has(id)) {
      next.delete(id);
    } else {
      next.add(id);
    }
    selected = next;
  }

  function toggleAll(): void {
    selected = allVisibleSelected ? new Set() : new Set(visible.map((i) => i.id));
  }

  async function propose(): Promise<void> {
    if (selectedIssues.length === 0) return;
    busy = true;
    error = "";
    try {
      proposalId = await proposeTagFix(selectedIssues.map((i) => i.id));
      preview = await previewTagFix(proposalId);
    } catch (err) {
      error = String(err);
      proposalId = null;
    } finally {
      busy = false;
    }
  }

  async function apply(): Promise<void> {
    if (proposalId === null || preview === null) return;
    const ok = await confirmDialog({
      title: "Aplicar correcciones de tags",
      message: `Se escribirán etiquetas en ${preview.file_count} fichero(s). Cada fichero se respalda antes de escribir y la operación queda en el historial de planes (deshacer disponible en la Bitácora).`,
      confirmLabel: "Aplicar con respaldo",
      danger: true,
    });
    if (!ok) return;
    busy = true;
    error = "";
    try {
      const report = await applyTagFix(proposalId);
      lastAppliedPlanId = report.plan_id;
      message =
        report.errors.length === 0
          ? `${report.updated_files} archivo(s) actualizados. Respaldos creados; puedes deshacer desde la Bitácora.`
          : `${report.updated_files} corregidos, ${report.errors.length} errores: ${report.errors.join("; ")}`;
      preview = null;
      proposalId = null;
      await load();
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }

  async function ignoreIssue(issue: TagIssue): Promise<void> {
    const reason = window.prompt("Motivo para ignorar esta incidencia (opcional):") ?? undefined;
    busy = true;
    error = "";
    try {
      await setTagIssueStatus(issue.id, "ignored", reason === "" ? undefined : reason);
      await load();
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }

  let unlistenEvents: (() => void) | null = null;

  onMount(() => {
    void subscribeEvents((ev) => {
      if (ev.type === "AuditProgress") {
        deepProgress = ev.payload as unknown as AuditProgressPayload;
      }
    }).then((fn) => {
      unlistenEvents = fn;
    });
  });

  onDestroy(() => {
    unlistenEvents?.();
  });

  $effect(() => {
    void refreshSignal;
    void libraryRoots;
    void load();
  });
</script>

<section class="card">
  <header class="head">
    <div>
      <h3>Salud de tags</h3>
      <p class="sub">
        Detección mecánica de metadatos sospechosos. Solo lectura por defecto:
        corregir exige permiso de escritura en la raíz y respaldo previo.
      </p>
    </div>
    <div class="actions">
      <button type="button" onclick={instant} disabled={busy || deepRunning}>
        {busy && !deepRunning ? "Analizando…" : "Analizar ahora"}
      </button>
      <select bind:value={deepRoot} disabled={deepRunning} aria-label="Raíz del análisis profundo">
        <option value="">Toda la biblioteca</option>
        {#each libraryRoots as root (root.root_path)}
          <option value={root.root_path}>{root.label ?? root.root_path}</option>
        {/each}
      </select>
      {#if deepRunning}
        <button type="button" onclick={pause}>Pausar</button>
      {:else}
        <button type="button" onclick={deep} disabled={busy}>Análisis profundo</button>
      {/if}
    </div>
  </header>

  {#if deepRunning && deepProgress}
    <p class="progress">
      Leyendo ficheros: {deepProgress.processed}/{deepProgress.total} ·
      {deepProgress.issues_found} incidencias nuevas
    </p>
  {:else if deepRunning}
    <p class="progress">Análisis profundo en curso…</p>
  {/if}

  {#if lastRun}
    <p class="lastrun">
      Último análisis ({lastRun.mode === "instant" ? "instantáneo" : "profundo"}):
      {lastRun.files_read} ficheros leídos · {lastRun.issues_found} incidencias nuevas
    </p>
  {/if}

  <div class="stats">
    <span class="stat critical">Críticas: {counts.critical}</span>
    <span class="stat warning">Avisos: {counts.warning}</span>
    <span class="stat info">Informativas: {counts.info}</span>
  </div>

  <div class="filters">
    <select bind:value={severityFilter} aria-label="Filtrar por severidad">
      <option value="">Toda severidad</option>
      <option value="critical">Crítica</option>
      <option value="warning">Aviso</option>
      <option value="info">Informativa</option>
    </select>
    <select bind:value={statusFilter} aria-label="Filtrar por estado">
      <option value="">Todo estado</option>
      <option value="open">Abiertas</option>
      <option value="ignored">Ignoradas</option>
      <option value="resolved">Resueltas</option>
    </select>
    <input type="text" bind:value={ruleFilter} placeholder="Regla (R01…R10)" aria-label="Filtrar por regla" />
    <button type="button" onclick={load} disabled={loading}>Recargar</button>
  </div>

  {#if error}<p class="error">{error}</p>{/if}
  {#if message}<p class="ok">{message}</p>{/if}
  {#if lastAppliedPlanId}
    <button type="button" class="link" onclick={() => onOpenPlan(lastAppliedPlanId)}>
      Ver en bitácora →
    </button>
  {/if}
  {#if !writeEnabled}
    <p class="hint">
      Ninguna raíz tiene permiso de escritura: puedes analizar y previsualizar, pero no aplicar.
      Actívalo en Seguridad si quieres corregir.
    </p>
  {/if}

  {#if loading}
    <p class="hint">Cargando incidencias…</p>
  {:else if visible.length === 0}
    <p class="hint">Sin incidencias que mostrar con estos filtros.</p>
  {:else}
    <table>
      <thead>
        <tr>
          <th><input type="checkbox" checked={allVisibleSelected} onchange={toggleAll} aria-label="Seleccionar todo" /></th>
          <th>Regla</th>
          <th>Severidad</th>
          <th>Estado</th>
          <th>Detalle</th>
          <th></th>
        </tr>
      </thead>
      <tbody>
        {#each visible as issue (issue.id)}
          <tr>
            <td>
              <input
                type="checkbox"
                checked={selected.has(issue.id)}
                onchange={() => toggle(issue.id)}
                disabled={issue.status !== "open"}
                aria-label={`Seleccionar incidencia ${issue.rule_id}`}
              />
            </td>
            <td class="rule" title={issue.rule_id}>{ruleLabel(issue.rule_id)}</td>
            <td><span class="badge {issue.severity}">{SEVERITY_LABELS[issue.severity]}</span></td>
            <td>{STATUS_LABELS[issue.status]}</td>
            <td class="detail" title={issue.evidence_json}>{evidenceSummary(issue)}</td>
            <td>
              {#if issue.status === "open"}
                <button type="button" class="link" onclick={() => ignoreIssue(issue)} disabled={busy}>
                  Ignorar
                </button>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>

    <footer class="foot">
      <span>{selectedIssues.length} seleccionada(s)</span>
      <button
        type="button"
        class="primary"
        onclick={propose}
        disabled={busy || selectedIssues.length === 0}
        title={writeEnabled ? "" : "Requiere permiso de escritura en alguna raíz"}
      >
        Proponer corrección…
      </button>
    </footer>
  {/if}

  {#if preview}
    <TagDiffModal
      {preview}
      {busy}
      onApply={apply}
      onCancel={() => {
        preview = null;
        proposalId = null;
      }}
    />
  {/if}
</section>

<style>
  .card {
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    padding: 16px;
    display: grid;
    gap: 10px;
  }

  .head { display: flex; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  h3 { margin: 0 0 4px; font-size: 15px; color: var(--text); }
  .sub { margin: 0; color: var(--muted); font-size: 12.5px; max-width: 52ch; }
  .actions { display: flex; gap: 8px; align-items: flex-start; flex-wrap: wrap; }

  button, select, input[type="text"] {
    padding: 7px 12px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: 12.5px;
  }
  button { cursor: pointer; }
  button:disabled { opacity: 0.5; cursor: not-allowed; }
  .primary { background: var(--accent); border-color: var(--accent); color: var(--bg); font-weight: 600; }
  .link { background: none; border: none; color: var(--accent); padding: 2px 4px; text-decoration: underline; }

  .progress, .lastrun, .hint { margin: 0; color: var(--muted); font-size: 12.5px; }
  .error { margin: 0; color: var(--red); font-size: 12.5px; }
  .ok { margin: 0; color: var(--green); font-size: 12.5px; }

  .stats { display: flex; gap: 8px; flex-wrap: wrap; }
  .stat { font-size: 12px; padding: 3px 10px; border-radius: 999px; border: 1px solid var(--border); }
  .stat.critical { color: var(--red); }
  .stat.warning { color: var(--yellow); }
  .stat.info { color: var(--muted); }

  .filters { display: flex; gap: 8px; flex-wrap: wrap; }

  table { width: 100%; border-collapse: collapse; font-size: 12.5px; }
  th { text-align: left; color: var(--muted); font-weight: 500; padding: 5px 6px; border-bottom: 1px solid var(--border); }
  td { padding: 6px; border-bottom: 1px solid var(--border); color: var(--text); vertical-align: middle; }
  .rule { max-width: 24ch; }
  .detail { max-width: 40ch; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-family: var(--mono); font-size: 11.5px; }

  .badge { font-size: 11px; padding: 2px 8px; border-radius: 999px; border: 1px solid var(--border); }
  .badge.critical { color: var(--red); border-color: var(--red); }
  .badge.warning { color: var(--yellow); border-color: var(--yellow); }
  .badge.info { color: var(--muted); }

  .foot { display: flex; justify-content: space-between; align-items: center; color: var(--muted); font-size: 12.5px; }
</style>
