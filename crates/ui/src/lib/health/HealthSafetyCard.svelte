<script lang="ts">
  import Icon from "../Icon.svelte";
  import type { LibraryRoot, LibrarySafetyState, MutationPlanSummary } from "../types";

  interface Props {
    safety: LibrarySafetyState | null;
    historyError: string;
    historyMsg: string;
    libraryRoots: LibraryRoot[];
    rootBusy: boolean;
    retentionDays: number;
    safetyBusy: boolean;
    mutationPlans: MutationPlanSummary[];
    onToggleRoot: (root: LibraryRoot) => void | Promise<void>;
    onSaveRetention: () => void | Promise<void>;
    onPruneBackups: () => void | Promise<void>;
    onUndoPlan: (planId: string) => void | Promise<void>;
  }

  let {
    safety,
    historyError,
    historyMsg,
    libraryRoots,
    rootBusy,
    retentionDays = $bindable(),
    safetyBusy,
    mutationPlans,
    onToggleRoot,
    onSaveRetention,
    onPruneBackups,
    onUndoPlan,
  }: Props = $props();
</script>

<section class="panel">
  <header class="panel-head">
    <h3>Seguridad y auditoría</h3>
    <p>
      {#if safety}
        Modo {safety.write_mode === "read_only"
          ? "solo lectura"
          : "aprobación explícita"} · copias de seguridad en {safety.backup_dir} · retención{" "}
        {safety.backup_retention_days} día(s)
      {:else}
        Cargando estado de seguridad…
      {/if}
    </p>
  </header>
  {#if historyError}<div class="notice error">{historyError}</div>{/if}
  {#if historyMsg}<div class="notice ok">{historyMsg}</div>{/if}

  <div class="safety-block">
    <div class="safety-block-head">
      <div>
        <h4>Permisos de escritura por raíz</h4>
        <p class="hint">
          Con la escritura global desbloqueada, solo se pueden mutar archivos dentro de las
          raíces activadas aquí.
        </p>
      </div>
    </div>
    {#if libraryRoots.length === 0}
      <p class="hint">No hay raíces de biblioteca registradas.</p>
    {:else}
      <ul class="root-list">
        {#each libraryRoots as root (root.root_path)}
          <li class="root-row">
            <div class="root-meta">
              <span class="path">{root.root_path}</span>
              {#if root.label}<span class="muted">· {root.label}</span>{/if}
            </div>
            <div class="root-actions">
              <span class="badge" class:lossless={root.write_enabled}>
                {root.write_enabled ? "escritura permitida" : "solo lectura"}
              </span>
              <button
                type="button"
                class={root.write_enabled ? "secondary" : ""}
                onclick={() => void onToggleRoot(root)}
                disabled={rootBusy}
              >
                {root.write_enabled ? "Bloquear escritura" : "Habilitar escritura"}
              </button>
            </div>
          </li>
        {/each}
      </ul>
    {/if}
  </div>

  <div class="safety-block">
    <div class="safety-block-head">
      <div>
        <h4>Retención de copias de seguridad</h4>
        <p class="hint">
          Los planes aplicados conservan su backup para poder deshacerse; al superar la retención
          se marcan como expirados. El undo elimina su copia al completarse.
        </p>
      </div>
    </div>
    <div class="retention-row">
      <label>
        Días de retención
        <input
          type="number"
          min="0"
          max="3650"
          bind:value={retentionDays}
          aria-label="Días de retención de copias de seguridad"
        />
      </label>
      <button
        type="button"
        class="secondary"
        onclick={() => void onSaveRetention()}
        disabled={safetyBusy}
      >
        Guardar retención
      </button>
      <button
        type="button"
        class="secondary"
        onclick={() => void onPruneBackups()}
        disabled={safetyBusy}
      >
        <Icon name="refresh" size={13} /> Limpiar copias obsoletas
      </button>
    </div>
  </div>

  {#if mutationPlans.length === 0}
    <p class="hint">Todavía no hay planes de mutación registrados.</p>
  {:else}
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Tipo</th>
            <th>Descripción</th>
            <th>Archivos</th>
            <th>Estado</th>
            <th></th>
          </tr>
        </thead>
        <tbody>
          {#each mutationPlans as plan (plan.id)}
            <tr>
              <td>{plan.kind}</td>
              <td>{plan.description ?? "—"}</td>
              <td class="mono-cell">{plan.file_count}</td>
              <td><span class="badge">{plan.status}</span></td>
              <td>
                {#if plan.status === "applied" || plan.status === "failed"}
                  <button
                    type="button"
                    class="secondary"
                    onclick={() => void onUndoPlan(plan.id)}
                  >
                    Deshacer
                  </button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>

<style>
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

  .notice {
    padding: 0.55rem 0.8rem;
    border-radius: var(--radius-sm);
    font-size: 0.82rem;
    border: 1px solid var(--border-subtle);
  }

  .notice.error {
    background: var(--danger-soft);
    color: var(--danger);
    border-color: rgba(214, 134, 126, 0.35);
  }

  .notice.ok {
    background: var(--ok-soft);
    color: var(--ok);
    border-color: rgba(147, 184, 157, 0.35);
  }

  .path {
    font-family: var(--font-mono);
    font-size: 0.7rem;
    color: var(--text-muted);
    word-break: break-all;
    margin-top: 0.15rem;
  }

  .hint {
    font-size: 0.8rem;
    color: var(--text-secondary);
  }

  .muted {
    color: var(--text-muted);
    font-size: 0.78rem;
  }

  .mono-cell {
    font-family: var(--font-mono);
    font-size: 0.74rem;
    color: var(--text-secondary);
  }

  .table-wrap {
    overflow: auto;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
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
    vertical-align: top;
  }

  th {
    font-size: 0.65rem;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--text-muted);
    background: var(--bg-inset);
  }

  .safety-block {
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
    padding: 0.75rem 0.85rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
  }

  .safety-block-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
  }

  .safety-block h4 {
    margin: 0 0 0.25rem;
    font-family: var(--font-display);
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--text-primary);
  }

  .root-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .root-row {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 0.55rem;
    padding: 0.5rem 0.6rem;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }

  .root-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.4rem;
    min-width: 0;
  }

  .root-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .retention-row {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 0.55rem;
  }

  .retention-row label {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: 0.68rem;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: var(--text-muted);
  }

  .retention-row input {
    width: 110px;
    text-transform: none;
    letter-spacing: normal;
  }
</style>
