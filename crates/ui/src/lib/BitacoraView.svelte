<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import { confirmDialog } from "./confirm";
  import {
    getMutationPlanDetail,
    listMutationPlansPage,
    undoMutationPlan,
  } from "./api/library";
  import {
    canUndoPlan,
    kindLabel,
    statusLabel,
    statusTone,
    KIND_OPTIONS,
    PAGE_SIZE,
    STATUS_OPTIONS,
  } from "./bitacora";
  import type { MutationPlanDetail, MutationPlanSummary } from "./types";

  let {
    highlightPlanId = "",
    onNavigateSafety = () => {},
  }: {
    highlightPlanId?: string;
    onNavigateSafety?: () => void;
  } = $props();

  let plans = $state<MutationPlanSummary[]>([]);
  let total = $state(0);
  let offset = $state(0);
  let kindFilter = $state("");
  let statusFilter = $state("");
  let loading = $state(false);
  let loadError = $state("");
  let expandedId = $state("");
  let detail = $state<MutationPlanDetail | null>(null);
  let detailLoading = $state(false);
  let detailError = $state("");
  let undoBusyId = $state("");
  let undoErrors = $state<Record<string, string>>({});
  let undoNotices = $state<Record<string, string>>({});
  let refreshTimer: ReturnType<typeof setInterval> | null = null;

  async function loadPage() {
    loading = true;
    loadError = "";
    try {
      const page = await listMutationPlansPage({
        limit: PAGE_SIZE,
        offset,
        kind: kindFilter || null,
        status: statusFilter || null,
      });
      plans = page.plans;
      total = page.total;
    } catch (e) {
      loadError = e instanceof Error ? e.message : String(e);
    } finally {
      loading = false;
    }
  }

  function applyFilters() {
    offset = 0;
    expandedId = "";
    detail = null;
    void loadPage();
  }

  function changePage(delta: number) {
    offset = Math.max(0, offset + delta * PAGE_SIZE);
    expandedId = "";
    detail = null;
    void loadPage();
  }

  async function toggleDetail(planId: string) {
    if (expandedId === planId) {
      expandedId = "";
      detail = null;
      return;
    }
    expandedId = planId;
    detail = null;
    detailError = "";
    detailLoading = true;
    try {
      detail = await getMutationPlanDetail(planId);
    } catch (e) {
      detailError = e instanceof Error ? e.message : String(e);
    } finally {
      detailLoading = false;
    }
  }

  async function handleUndo(plan: MutationPlanSummary) {
    // Texto de confirmación reutilizado de HealthView.handleUndoPlan (regla del lote A4).
    const confirmed = await confirmDialog({
      title: "Deshacer plan de mutación",
      message: "Se restaurarán las copias de seguridad de este plan y se desharán sus cambios.",
      details: [
        `Plan: ${plan.id}`,
        "Si algún archivo cambió después de aplicar el plan, no se sobrescribirá.",
        "El modo solo lectura o una raíz sin permiso de escritura bloquean el undo.",
      ],
      confirmLabel: "Deshacer plan",
      danger: true,
    });
    if (!confirmed) return;
    undoBusyId = plan.id;
    undoErrors[plan.id] = "";
    undoNotices[plan.id] = "";
    try {
      const report = await undoMutationPlan(plan.id);
      undoNotices[plan.id] =
        `${report.restored_files} archivo(s) restaurados` +
        (report.moved_back_files > 0 ? ` · ${report.moved_back_files} movidos de vuelta` : "") +
        (report.removed_files > 0 ? ` · ${report.removed_files} creados eliminados` : "");
      if (report.errors.length > 0) {
        undoErrors[plan.id] = report.errors.join(" · ");
      }
      await loadPage();
      if (expandedId === plan.id) {
        detail = await getMutationPlanDetail(plan.id);
      }
    } catch (e) {
      undoErrors[plan.id] = e instanceof Error ? e.message : String(e);
    } finally {
      undoBusyId = "";
    }
  }

  function fmtDate(iso: string): string {
    return new Date(iso).toLocaleString("es-ES", {
      dateStyle: "medium",
      timeStyle: "short",
    });
  }

  function baseName(path: string): string {
    return path.split("/").pop() ?? path;
  }

  onMount(() => {
    void loadPage().then(() => {
      if (highlightPlanId) {
        setTimeout(() => {
          document
            .getElementById(`bitacora-plan-${highlightPlanId}`)
            ?.scrollIntoView({ behavior: "smooth", block: "center" });
        }, 120);
      }
    });
    refreshTimer = setInterval(() => {
      // No refrescar mientras se lee un detalle o se deshace: evita saltos.
      if (!expandedId && !undoBusyId) void loadPage();
    }, 10000);
  });

  onDestroy(() => {
    if (refreshTimer) clearInterval(refreshTimer);
  });

  const totalPages = $derived(Math.max(1, Math.ceil(total / PAGE_SIZE)));
  const currentPage = $derived(Math.floor(offset / PAGE_SIZE) + 1);
</script>

<section class="bitacora-view">
  <header class="bitacora-head">
    <h2><Icon name="book" size={18} /> Bitácora</h2>
    <p class="bitacora-sub">
      Cada cambio aprobado deja aquí su historia: qué se tocó, cuándo y dónde
      está su respaldo. Nada se escribe sin tu aprobación.
    </p>
  </header>

  <div class="bitacora-filters">
    <label>
      Tipo
      <select bind:value={kindFilter} onchange={applyFilters}>
        <option value="">Todos</option>
        {#each KIND_OPTIONS as opt (opt.value)}
          <option value={opt.value}>{opt.label}</option>
        {/each}
      </select>
    </label>
    <label>
      Estado
      <select bind:value={statusFilter} onchange={applyFilters}>
        <option value="">Todos</option>
        {#each STATUS_OPTIONS as opt (opt.value)}
          <option value={opt.value}>{opt.label}</option>
        {/each}
      </select>
    </label>
    {#if loading}<span class="bitacora-loading">Cargando…</span>{/if}
  </div>

  {#if loadError}
    <div class="notice error" role="alert">{loadError}</div>
  {/if}

  {#if !loading && plans.length === 0}
    <div class="bitacora-empty">
      {#if kindFilter || statusFilter}
        <p>Nada con esos filtros.</p>
        <button
          type="button"
          onclick={() => {
            kindFilter = "";
            statusFilter = "";
            applyFilters();
          }}
        >
          Limpiar filtros
        </button>
      {:else}
        <p class="empty-sacred">Todavía no se ha tocado nada. La biblioteca está intacta.</p>
      {/if}
    </div>
  {:else}
    <ol class="bitacora-list">
      {#each plans as plan (plan.id)}
        <li
          id={`bitacora-plan-${plan.id}`}
          class="bitacora-entry"
          class:highlight={plan.id === highlightPlanId}
        >
          <div class="entry-row">
            <span class="chip chip-kind">{kindLabel(plan.kind)}</span>
            <span class={`chip chip-${statusTone(plan.status)}`}>{statusLabel(plan.status)}</span>
            <span class="entry-meta">
              {plan.file_count} archivo(s) · {fmtDate(plan.created_at)}
              {#if plan.status === "undone" && plan.undone_at}
                · deshecho el {fmtDate(plan.undone_at)}
              {/if}
            </span>
          </div>
          {#if plan.description}
            <p class="entry-desc">{plan.description}</p>
          {/if}
          <div class="entry-actions">
            <button
              type="button"
              aria-expanded={expandedId === plan.id}
              onclick={() => void toggleDetail(plan.id)}
            >
              {expandedId === plan.id ? "Ocultar detalle" : "Detalle"}
            </button>
            {#if canUndoPlan(plan.status)}
              <button
                type="button"
                class="danger"
                disabled={undoBusyId === plan.id}
                onclick={() => void handleUndo(plan)}
              >
                {undoBusyId === plan.id ? "Deshaciendo…" : "Deshacer"}
              </button>
            {/if}
            {#if plan.status === "preview"}
              <span class="entry-hint">Propuesto: se aplica o caduca desde su flujo original.</span>
            {/if}
          </div>
          {#if undoNotices[plan.id]}
            <div class="notice ok">{undoNotices[plan.id]}</div>
          {/if}
          {#if undoErrors[plan.id]}
            <div class="notice error" role="alert">
              {undoErrors[plan.id]}
              <button type="button" onclick={() => void handleUndo(plan)}>Reintentar</button>
            </div>
          {/if}
          {#if expandedId === plan.id}
            <div class="entry-detail">
              {#if detailLoading}
                <p>Cargando detalle…</p>
              {:else if detailError}
                <div class="notice error" role="alert">{detailError}</div>
              {:else if detail}
                <ul class="file-list">
                  {#each detail.files as file (file.position)}
                    <li class="file-row">
                      <span class="file-action">{file.action}</span>
                      <span class="file-path" title={file.path}>{baseName(file.path)}</span>
                      {#if file.backup_path}
                        <code class="file-backup" title="Ruta del respaldo">{file.backup_path}</code>
                      {:else}
                        <span class="file-backup none">sin respaldo registrado</span>
                      {/if}
                      {#if file.after_path}
                        <span class="file-after" title={file.after_path}>→ {baseName(file.after_path)}</span>
                      {/if}
                      <span class={`chip chip-${statusTone(file.status)}`}>{file.status}</span>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {/if}
        </li>
      {/each}
    </ol>
  {/if}

  {#if total > PAGE_SIZE}
    <footer class="bitacora-pager">
      <button type="button" disabled={offset === 0 || loading} onclick={() => changePage(-1)}>
        ← Anteriores
      </button>
      <span>Página {currentPage} de {totalPages} · {total} planes</span>
      <button
        type="button"
        disabled={offset + PAGE_SIZE >= total || loading}
        onclick={() => changePage(1)}
      >
        Siguientes →
      </button>
    </footer>
  {/if}

  <p class="bitacora-foot">
    ¿Faltan permisos para deshacer?
    <button type="button" class="link" onclick={onNavigateSafety}>Revisar Salud → Seguridad</button>
  </p>
</section>

<style>
  .bitacora-view { display: flex; flex-direction: column; gap: 0.9rem; padding: 1.2rem 1.4rem; }
  .bitacora-head h2 { display: flex; align-items: center; gap: 0.5rem; margin: 0; font-family: var(--font-display); }
  .bitacora-sub { margin: 0.3rem 0 0; color: var(--text-secondary); font-size: 0.85rem; max-width: 60ch; }
  .bitacora-filters { display: flex; gap: 1rem; align-items: end; flex-wrap: wrap; }
  .bitacora-filters label { display: flex; flex-direction: column; gap: 0.25rem; font-size: 0.78rem; color: var(--text-secondary); }
  .bitacora-loading { font-size: 0.78rem; color: var(--text-secondary); }
  .bitacora-empty { padding: 2.5rem 1rem; text-align: center; background: var(--bg-inset); border: 1px solid var(--border-subtle); border-radius: 10px; }
  .empty-sacred { font-family: var(--font-display); font-size: 1.05rem; color: var(--text-secondary); }
  .bitacora-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.6rem; }
  .bitacora-entry { background: var(--bg-inset); border: 1px solid var(--border-subtle); border-radius: 10px; padding: 0.75rem 0.9rem; }
  .bitacora-entry.highlight { animation: highlight-fade 3s ease-out forwards; }
  @keyframes highlight-fade {
    from { box-shadow: var(--ring); border-color: var(--accent); }
    to { box-shadow: 0 0 0 0 transparent; border-color: var(--border-subtle); }
  }
  @media (prefers-reduced-motion: reduce) {
    .bitacora-entry.highlight { animation: none; border-color: var(--accent); }
  }
  .entry-row { display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap; }
  .entry-meta { font-family: var(--font-display); font-size: 0.78rem; color: var(--text-secondary); }
  .entry-desc { margin: 0.35rem 0 0; font-size: 0.85rem; }
  .entry-actions { display: flex; gap: 0.5rem; align-items: center; margin-top: 0.5rem; flex-wrap: wrap; }
  .entry-hint { font-size: 0.75rem; color: var(--text-secondary); }
  .chip { font-size: 0.72rem; padding: 0.12rem 0.5rem; border-radius: 999px; border: 1px solid var(--border-subtle); }
  .chip-kind { background: var(--accent-soft); color: var(--accent); border-color: transparent; }
  .chip-ok { background: var(--ok-soft); color: var(--ok); border-color: transparent; }
  .chip-warn { background: var(--warn-soft); color: var(--warn); border-color: transparent; }
  .chip-bad { background: var(--danger-soft); color: var(--danger); border-color: transparent; }
  .chip-muted { color: var(--text-secondary); }
  .notice { font-size: 0.8rem; padding: 0.4rem 0.6rem; border-radius: 8px; margin-top: 0.5rem; display: flex; gap: 0.6rem; align-items: center; flex-wrap: wrap; }
  .notice.ok { background: var(--ok-soft); color: var(--ok); }
  .notice.error { background: var(--danger-soft); color: var(--danger); }
  .entry-detail { margin-top: 0.6rem; border-top: 1px solid var(--border-subtle); padding-top: 0.6rem; }
  .file-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.4rem; }
  .file-row { display: flex; gap: 0.6rem; align-items: center; flex-wrap: wrap; font-size: 0.8rem; }
  .file-action { font-size: 0.72rem; color: var(--text-secondary); min-width: 7ch; }
  .file-path { font-weight: 600; }
  .file-backup { font-family: var(--font-mono); font-size: 0.7rem; color: var(--text-secondary); word-break: break-all; }
  .file-backup.none { font-style: italic; }
  .file-after { font-size: 0.75rem; color: var(--text-secondary); }
  .bitacora-pager { display: flex; gap: 0.8rem; align-items: center; justify-content: center; font-size: 0.8rem; color: var(--text-secondary); }
  .bitacora-foot { font-size: 0.78rem; color: var(--text-secondary); }
  button.link { background: none; border: none; color: var(--accent); cursor: pointer; padding: 0; font-size: inherit; text-decoration: underline; }
</style>
