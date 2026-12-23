<script lang="ts">
  import { onMount } from "svelte";
  import {
    autotagApply,
    autotagPlan,
    autotagPreview,
    getLibraryHealth,
    getLibrarySafety,
    listLibraryRoots,
    listMutationPlans,
    pruneBackupCopies,
    reorganizeApply,
    reorganizePreview,
    reorganizeUndo,
    setBackupRetention,
    setLibraryRootWrite,
    undoMutationPlan,
  } from "./api";
  import { confirmDialog } from "./confirm";
  import Icon from "./Icon.svelte";
  import HealthReportCards from "./health/HealthReportCards.svelte";
  import HealthSafetyCard from "./health/HealthSafetyCard.svelte";
  import TagHealthCard from "./health/TagHealthCard.svelte";
  import type {
    AutoTagApplyReport,
    AutoTagAssignment,
    AutoTagPreviewItem,
    LibraryHealthReport,
    LibraryRoot,
    LibrarySafetyState,
    MutationPlanSummary,
    ReorganizeApplyReport,
    ReorganizePreview,
    ReorganizeUndoReport,
  } from "./types";

  const DEFAULT_TEMPLATE =
    "{LibraryRoot}/{Genre}/{AlbumArtist}/{Year}. {Album}/{Track:02d} - {Title}.{ext}";

  let report = $state<LibraryHealthReport | null>(null);
  let loading = $state(true);
  let loadError = $state("");
  let libraryRoots = $state<LibraryRoot[]>([]);

  let reorgRoot = $state("");
  let reorgTemplate = $state(DEFAULT_TEMPLATE);
  let reorgPreview = $state<ReorganizePreview | null>(null);
  let reorgBusy = $state(false);
  let reorgMessage = $state("");
  let reorgError = $state("");
  let lastApply = $state<ReorganizeApplyReport | null>(null);

  let autoItems = $state<AutoTagPreviewItem[]>([]);
  let autoBusy = $state(false);
  let autoError = $state("");
  let autoMessage = $state("");
  let autoSelections = $state<Record<string, number>>({});
  let embedCover = $state(true);
  let useStyleAsGenre = $state(true);
  let autoApplyReport = $state<AutoTagApplyReport | null>(null);
  let autoSearched = $state(false);

  let safety = $state<LibrarySafetyState | null>(null);
  let mutationPlans = $state<MutationPlanSummary[]>([]);
  let historyError = $state("");
  let historyMsg = $state("");
  let retentionDays = $state(30);
  let safetyBusy = $state(false);
  let rootBusy = $state(false);

  async function loadReport() {
    loading = true;
    loadError = "";
    try {
      report = await getLibraryHealth();
    } catch (e) {
      loadError = String(e);
    } finally {
      loading = false;
    }
  }

  async function loadSafetyAndHistory() {
    try {
      const [safetyState, plans] = await Promise.all([
        getLibrarySafety(),
        listMutationPlans(),
      ]);
      safety = safetyState;
      retentionDays = safetyState.backup_retention_days;
      mutationPlans = plans;
    } catch (e) {
      historyError = String(e);
    }
  }

  function formatBytes(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  async function handleUndoPlan(planId: string) {
    historyError = "";
    historyMsg = "";
    const confirmed = await confirmDialog({
      title: "Deshacer plan de mutación",
      message: "Se restaurarán las copias de seguridad de este plan y se desharán sus cambios.",
      details: [
        `Plan: ${planId}`,
        "Si algún archivo cambió después de aplicar el plan, no se sobrescribirá.",
        "El modo solo lectura o una raíz sin permiso de escritura bloquean el undo.",
      ],
      confirmLabel: "Deshacer plan",
      danger: true,
    });
    if (!confirmed) return;
    try {
      const report = await undoMutationPlan(planId);
      historyMsg = `Plan deshecho: ${report.restored_files} restaurado(s), ${report.moved_back_files} devuelto(s), ${report.removed_files} eliminado(s).`;
      await Promise.all([loadReport(), loadSafetyAndHistory(), loadRoots()]);
    } catch (e) {
      historyError = String(e);
    }
  }

  async function handleToggleRoot(root: LibraryRoot) {
    historyError = "";
    historyMsg = "";
    const next = !root.write_enabled;
    if (next) {
      const confirmed = await confirmDialog({
        title: "Habilitar escritura en esta raíz",
        message: `Se permitirán mutaciones de archivos dentro de ${root.root_path}.`,
        details: [
          "La escritura global también debe estar desbloqueada.",
          "Cada cambio seguirá pasando por vista previa, plan inmutable, copia de seguridad y undo.",
          "Puedes desactivar este permiso en cualquier momento.",
        ],
        confirmLabel: "Habilitar escritura",
      });
      if (!confirmed) return;
    }
    rootBusy = true;
    try {
      await setLibraryRootWrite(root.root_path, next);
      historyMsg = next
        ? `Escritura habilitada para ${root.root_path}.`
        : `Escritura bloqueada para ${root.root_path}.`;
      await Promise.all([loadRoots(), loadSafetyAndHistory()]);
    } catch (e) {
      historyError = String(e);
    } finally {
      rootBusy = false;
    }
  }

  async function handleSaveRetention() {
    historyError = "";
    historyMsg = "";
    safetyBusy = true;
    try {
      const days = Math.max(0, Math.min(3650, Math.round(Number(retentionDays) || 0)));
      const state = await setBackupRetention(days);
      safety = state;
      retentionDays = state.backup_retention_days;
      historyMsg = `Retención de copias configurada en ${state.backup_retention_days} día(s).`;
    } catch (e) {
      historyError = String(e);
    } finally {
      safetyBusy = false;
    }
  }

  async function handlePruneBackups() {
    historyError = "";
    historyMsg = "";
    const confirmed = await confirmDialog({
      title: "Limpiar copias obsoletas",
      message: `Se eliminarán copias de planes deshechos, fallidos o con más de ${retentionDays} día(s).`,
      details: [
        "Los planes aplicados dentro de la retención conservan su copia para poder deshacerse.",
        "Los planes aplicados que superen la retención quedarán marcados como expirados y ya no se podrán deshacer.",
        "También se limpian cargas temporales de carátulas.",
      ],
      confirmLabel: "Limpiar copias",
      danger: true,
    });
    if (!confirmed) return;
    safetyBusy = true;
    try {
      const report = await pruneBackupCopies();
      historyMsg = `Limpieza completada: ${report.pruned_plan_dirs} carpeta(s) de plan, ${report.pruned_staged_files} archivo(s) temporal(es), ${formatBytes(report.bytes_freed)} liberados.`;
      await Promise.all([loadSafetyAndHistory(), loadReport()]);
    } catch (e) {
      historyError = String(e);
    } finally {
      safetyBusy = false;
    }
  }

  async function loadRoots() {
    try {
      libraryRoots = await listLibraryRoots();
      if (!reorgRoot && libraryRoots.length > 0) {
        reorgRoot = libraryRoots[0].root_path;
      }
    } catch {
      // Roots are optional; the user can still type one manually.
    }
  }

  onMount(() => {
    void loadReport();
    void loadRoots();
    void loadSafetyAndHistory();
  });

  function statusLabel(status: string): string {
    if (status === "auto_accept") return "Coincidencia alta";
    if (status === "needs_review") return "Revisar";
    return "Sin resultados";
  }

  function pct(score: number | null): string {
    if (score === null || score === undefined) return "—";
    return `${Math.round(score * 100)}%`;
  }

  function reorgRequest() {
    return { root: reorgRoot.trim(), path_template: reorgTemplate.trim() };
  }

  async function handleReorgPreview() {
    reorgError = "";
    reorgMessage = "";
    lastApply = null;
    if (!reorgRoot.trim() || !reorgTemplate.trim()) {
      reorgError = "Indica la raíz de la biblioteca y la plantilla de rutas.";
      return;
    }
    reorgBusy = true;
    try {
      reorgPreview = await reorganizePreview(reorgRequest());
    } catch (e) {
      reorgError = String(e);
      reorgPreview = null;
    } finally {
      reorgBusy = false;
    }
  }

  async function handleReorgApply() {
    reorgError = "";
    reorgMessage = "";
    if (!reorgPreview || reorgPreview.changed_files === 0) return;
    const confirmed = await confirmDialog({
      title: "Aplicar reorganización",
      message: `Se moverán ${reorgPreview.changed_files} archivo(s) (${reorgPreview.conflicts} conflicto(s) se omitirán). Se guardará copia de seguridad y podrás deshacer.`,
      details: previewRows
        .slice(0, 80)
        .map(
          (item) =>
            `${item.title}: ${item.current_path} → ${item.new_path}${item.warning ? ` · ${item.warning}` : ""}`,
        ),
      confirmLabel: "Mover archivos",
    });
    if (!confirmed) return;
    reorgBusy = true;
    try {
      lastApply = await reorganizeApply(reorgPreview.plan_id);
      reorgMessage = `Movidas ${lastApply.moved_files} pista(s) en ${lastApply.updated_albums} álbum(es).`;
      reorgPreview = null;
      await Promise.all([loadReport(), loadSafetyAndHistory()]);
    } catch (e) {
      reorgError = String(e);
    } finally {
      reorgBusy = false;
    }
  }

  async function handleReorgUndo() {
    reorgError = "";
    const confirmed = await confirmDialog({
      title: "Deshacer reorganización",
      message:
        "Se devolverán los archivos y carátulas a sus rutas anteriores y se restaurará la base de datos.",
      details: [
        "Si algún archivo cambió después de aplicar el plan, no se moverá.",
        "La raíz debe tener permiso de escritura y la escritura global estar desbloqueada.",
      ],
      confirmLabel: "Deshacer reorganización",
      danger: true,
    });
    if (!confirmed) return;
    reorgBusy = true;
    try {
      const undo: ReorganizeUndoReport = await reorganizeUndo();
      reorgMessage = `Restauradas ${undo.restored_files} pista(s).`;
      reorgPreview = null;
      await loadReport();
    } catch (e) {
      reorgError = String(e);
    } finally {
      reorgBusy = false;
    }
  }

  async function handleAutoPreview() {
    autoError = "";
    autoMessage = "";
    autoApplyReport = null;
    autoBusy = true;
    try {
      const response = await autotagPreview({ limit: 20 });
      autoItems = response.items;
      autoSearched = true;
      const selections: Record<string, number> = {};
      for (const item of response.items) {
        const first = item.candidates[0];
        if (first) selections[item.album_id] = first.release_id;
      }
      autoSelections = selections;
    } catch (e) {
      autoError = String(e);
    } finally {
      autoBusy = false;
    }
  }

  function selectCandidate(albumId: string, releaseId: number) {
    autoSelections = { ...autoSelections, [albumId]: releaseId };
  }

  function autoAssignments(): AutoTagAssignment[] {
    const out: AutoTagAssignment[] = [];
    for (const item of autoItems) {
      const releaseId = autoSelections[item.album_id];
      if (releaseId !== undefined) {
        out.push({ album_id: item.album_id, release_id: releaseId });
      }
    }
    return out;
  }

  async function handleAutoApply() {
    autoError = "";
    autoMessage = "";
    const assignments = autoAssignments();
    if (assignments.length === 0) {
      autoError = "Selecciona al menos una coincidencia.";
      return;
    }
    autoBusy = true;
    try {
      const plan = await autotagPlan({
        assignments,
        embed_cover: embedCover,
        use_style_as_genre: useStyleAsGenre,
      });
      const details = assignments.map((assignment) => {
        const item = autoItems.find((entry) => entry.album_id === assignment.album_id);
        const candidate = item?.candidates.find(
          (entry) => entry.release_id === assignment.release_id,
        );
        const source = `${item?.album_artist ?? assignment.album_id} — ${item?.album_title ?? ""}`;
        const target = candidate
          ? `${candidate.artist} — ${candidate.title} (${candidate.year ?? "?"})`
          : `release ${assignment.release_id}`;
        return `${source} → ${target}`;
      });
      const confirmed = await confirmDialog({
        title: "Aplicar auto-etiquetado Discogs",
        message: `${plan.description}${embedCover ? " · con carátula" : " · sin carátula"}. Se guardará copia de seguridad previa.`,
        details,
        confirmLabel: "Aplicar etiquetas",
      });
      if (!confirmed) {
        autoMessage = `Plan ${plan.plan_id} preparado (sin aplicar).`;
        return;
      }
      autoApplyReport = await autotagApply(plan.plan_id);
      autoMessage = `Aplicadas ${autoApplyReport.applied_albums} coincidencia(s) en ${autoApplyReport.applied_files} archivo(s).`;
      await Promise.all([loadReport(), loadSafetyAndHistory()]);
    } catch (e) {
      autoError = String(e);
    } finally {
      autoBusy = false;
    }
  }

  const previewRows = $derived(
    (reorgPreview?.items ?? []).filter((item) => item.changed).slice(0, 200),
  );
</script>

<div class="health-view">
  <header class="view-head">
    <div>
      <p class="eyebrow">Mantenimiento</p>
      <h2 class="view-title">Salud de la biblioteca</h2>
      <p class="view-sub">
        {#if report}
          {report.total_albums} álbumes · {report.total_tracks} pistas indexadas
        {:else}
          Analizando colección…
        {/if}
      </p>
    </div>
    <div class="header-actions">
      <button
        type="button"
        class="secondary"
        onclick={() => void loadReport()}
        disabled={loading}
      >
        <Icon name="refresh" size={14} />
        {loading ? "Analizando…" : "Actualizar"}
      </button>
    </div>
  </header>

  {#if loadError}
    <div class="notice error">{loadError}</div>
  {/if}

  {#if report}
    <section class="summary-grid" aria-label="Resumen de salud">
      <div class="stat-card">
        <span class="stat-label">Pistas faltantes</span>
        <strong class="stat-value">{report.total_missing_tracks}</strong>
      </div>
      <div class="stat-card">
        <span class="stat-label">Grupos duplicados</span>
        <strong class="stat-value">{report.total_duplicate_groups}</strong>
      </div>
      <div class="stat-card">
        <span class="stat-label">Lossy reemplazables</span>
        <strong class="stat-value">{report.total_lossy_upgrade_groups}</strong>
      </div>
      <div class="stat-card">
        <span class="stat-label">Álbumes incompletos</span>
        <strong class="stat-value">{report.total_incomplete_albums}</strong>
      </div>
    </section>
  {/if}

  <section class="panel">
    <header class="panel-head">
      <h3>Reorganizar biblioteca</h3>
      <p>Aplica una plantilla de rutas sobre los álbumes ya indexados con vista previa, movimiento atómico y undo.</p>
    </header>
    <div class="reorg-form">
      <label>
        Raíz de la biblioteca
        <select bind:value={reorgRoot} aria-label="Raíz de la biblioteca">
          {#if libraryRoots.length === 0}
            <option value="">(sin raíces configuradas)</option>
          {/if}
          {#each libraryRoots as root (root.root_path)}
            <option value={root.root_path}>{root.root_path}</option>
          {/each}
        </select>
      </label>
      <label class="template-field">
        Plantilla de ruta
        <input type="text" bind:value={reorgTemplate} />
      </label>
      <div class="form-actions">
        <button
          type="button"
          class="secondary"
          onclick={() => void handleReorgPreview()}
          disabled={reorgBusy}
        >
          <Icon name="search" size={13} /> Previsualizar
        </button>
        <button
          type="button"
          onclick={() => void handleReorgApply()}
          disabled={reorgBusy || !reorgPreview || reorgPreview.changed_files === 0}
        >
          <Icon name="check" size={13} /> Aplicar cambios
        </button>
        <button
          type="button"
          class="secondary"
          onclick={() => void handleReorgUndo()}
          disabled={reorgBusy}
        >
          <Icon name="refresh" size={13} /> Deshacer último
        </button>
      </div>
    </div>
    {#if reorgError}<div class="notice error">{reorgError}</div>{/if}
    {#if reorgMessage}<div class="notice ok">{reorgMessage}</div>{/if}
    {#if lastApply && lastApply.errors.length > 0}
      <ul class="error-list">
        {#each lastApply.errors as err}<li>{err}</li>{/each}
      </ul>
    {/if}
    {#if reorgPreview}
      <div class="preview-summary">
        {reorgPreview.changed_files} archivo(s) a mover · {reorgPreview.conflicts} conflicto(s)
      </div>
      {#if previewRows.length > 0}
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>Pista</th>
                <th>Ruta actual</th>
                <th>Ruta nueva</th>
                <th>Aviso</th>
              </tr>
            </thead>
            <tbody>
              {#each previewRows as item (item.track_id)}
                <tr>
                  <td class="cell-strong">{item.title}</td>
                  <td class="path">{item.current_path}</td>
                  <td class="path">{item.new_path}</td>
                  <td>
                    {#if item.warning}<span class="badge warn">{item.warning}</span>{/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
        {#if reorgPreview.changed_files > previewRows.length}
          <div class="hint">
            Mostrando {previewRows.length} de {reorgPreview.changed_files} archivos a mover.
          </div>
        {/if}
      {/if}
    {/if}
  </section>

  <section class="panel">
    <header class="panel-head">
      <h3>Auto-etiquetado Discogs</h3>
      <p>Busca coincidencias para álbumes sin etiquetar y aplica solo las que confirmes.</p>
    </header>
    <div class="form-actions">
      <button
        type="button"
        class="secondary"
        onclick={() => void handleAutoPreview()}
        disabled={autoBusy}
      >
        <Icon name="disc" size={13} />
        {autoBusy ? "Buscando…" : "Buscar candidatos"}
      </button>
      <label class="inline-check">
        <input type="checkbox" bind:checked={embedCover} /> Embeber carátula
      </label>
      <label class="inline-check">
        <input type="checkbox" bind:checked={useStyleAsGenre} /> Usar estilo como género
      </label>
      <button
        type="button"
        onclick={() => void handleAutoApply()}
        disabled={autoBusy || autoAssignments().length === 0}
      >
        <Icon name="check" size={13} /> Aplicar seleccionados
      </button>
    </div>
    {#if autoError}<div class="notice error">{autoError}</div>{/if}
    {#if autoMessage}<div class="notice ok">{autoMessage}</div>{/if}
    {#if autoApplyReport && autoApplyReport.errors.length > 0}
      <ul class="error-list">
        {#each autoApplyReport.errors as err}<li>{err}</li>{/each}
      </ul>
    {/if}
    {#if autoSearched && autoItems.length === 0}
      <div class="hint">No hay álbumes pendientes de etiquetar.</div>
    {/if}
    {#if autoItems.length > 0}
      <ul class="auto-list">
        {#each autoItems as item (item.album_id)}
          <li class="auto-item">
            <div class="auto-meta">
              <strong>{item.album_artist}</strong> — {item.album_title}
              {item.year ? `(${item.year})` : ""}
              <span class="badge" class:lossless={item.status === "auto_accept"}>
                {statusLabel(item.status)} · {pct(item.best_score)}
              </span>
            </div>
            {#if item.candidates.length > 0}
              <select
                aria-label={`Coincidencia para ${item.album_title}`}
                value={autoSelections[item.album_id] ?? item.candidates[0].release_id}
                onchange={(e) =>
                  selectCandidate(item.album_id, Number(e.currentTarget.value))}
              >
                {#each item.candidates as cand (cand.release_id)}
                  <option value={cand.release_id}>
                    {cand.artist} — {cand.title} ({cand.year ?? "?"}) · {Math.round(
                      cand.score * 100,
                    )}%
                  </option>
                {/each}
              </select>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <HealthSafetyCard
    {safety}
    {historyError}
    {historyMsg}
    {libraryRoots}
    {rootBusy}
    bind:retentionDays
    {safetyBusy}
    {mutationPlans}
    onToggleRoot={handleToggleRoot}
    onSaveRetention={handleSaveRetention}
    onPruneBackups={handlePruneBackups}
    onUndoPlan={handleUndoPlan}
  />

  <TagHealthCard {libraryRoots} refreshSignal={report} />

  {#if report}
    <HealthReportCards {report} />
  {/if}
</div>

<style>
  .health-view {
    display: flex;
    flex-direction: column;
    gap: 1.1rem;
  }

  .header-actions {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .notice {
    padding: 0.6rem 0.8rem;
    border-radius: var(--radius-md);
    font-size: 0.8rem;
    border: 1px solid var(--border-subtle);
  }

  .notice.error {
    background: var(--danger-soft);
    color: var(--danger);
    border-color: rgba(217, 139, 122, 0.32);
  }

  .notice.ok {
    background: var(--ok-soft);
    color: var(--ok);
    border-color: rgba(147, 184, 157, 0.3);
  }

  .summary-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 0.75rem;
  }

  .stat-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 0.85rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .stat-label {
    font-size: 0.62rem;
    font-weight: 700;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .stat-value {
    font-family: var(--font-mono);
    font-size: 1.5rem;
    color: var(--text-primary);
  }

  .panel {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 1rem 1.05rem;
    display: flex;
    flex-direction: column;
    gap: 0.8rem;
  }

  .panel-head h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.08rem;
    font-weight: 600;
  }

  .panel-head p {
    margin: 0.2rem 0 0;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  .reorg-form {
    display: flex;
    flex-wrap: wrap;
    gap: 0.65rem;
    align-items: flex-end;
  }

  .reorg-form label {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: 0.68rem;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: var(--text-muted);
    min-width: 180px;
  }

  .reorg-form .template-field {
    flex: 1;
    min-width: 260px;
  }

  .reorg-form select,
  .reorg-form input {
    text-transform: none;
    letter-spacing: normal;
    color: var(--text-primary);
  }

  .form-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }

  .inline-check {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  .preview-summary {
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  .table-wrap {
    overflow: auto;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-inset);
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.78rem;
  }

  th,
  td {
    text-align: left;
    padding: 0.45rem 0.6rem;
    border-bottom: 1px solid var(--border-subtle);
  }

  thead th {
    font-size: 0.62rem;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: var(--text-muted);
    background: rgba(36, 32, 26, 0.92);
  }

  tbody tr:last-child td {
    border-bottom: 0;
  }

  .cell-strong {
    font-weight: 600;
    color: var(--text-primary);
    white-space: nowrap;
  }

  .path {
    font-family: var(--font-mono);
    font-size: 0.69rem;
    color: var(--text-muted);
    word-break: break-all;
  }

  .badge.warn {
    color: var(--warn);
    border-color: rgba(217, 179, 108, 0.3);
    background: var(--warn-soft);
  }

  .hint {
    font-size: 0.78rem;
    color: var(--text-muted);
  }

  .error-list {
    margin: 0;
    padding-left: 1.1rem;
    font-size: 0.75rem;
    color: var(--danger);
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
  }

  .auto-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .auto-item {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 0.5rem;
    align-items: center;
    padding: 0.5rem 0.6rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }

  .auto-meta {
    font-size: 0.8rem;
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    align-items: center;
  }

  .auto-item select {
    min-width: 280px;
    max-width: 100%;
    font-size: 0.75rem;
  }

</style>
