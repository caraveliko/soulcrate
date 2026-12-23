<script lang="ts">
  import type { DownloadRecord } from "../types";
  import {
    downloadPercent,
    formatSpeed,
    isUploadActive,
    uploadPercent,
    type UploadItem,
  } from "./format";

  interface Props {
    uploadList: UploadItem[];
    uploadLimitInput: string;
    downloads: DownloadRecord[];
    loadingDownloads: boolean;
    onApplyUploadLimit: () => void | Promise<void>;
    onCancelUpload: (item: UploadItem) => void | Promise<void>;
    onProcessStaged: () => void | Promise<void>;
    onRefreshDownloads: () => void | Promise<void>;
    onCancelDownload: (id: string) => void | Promise<void>;
  }

  let {
    uploadList,
    uploadLimitInput = $bindable(),
    downloads,
    loadingDownloads,
    onApplyUploadLimit,
    onCancelUpload,
    onProcessStaged,
    onRefreshDownloads,
    onCancelDownload,
  }: Props = $props();
</script>

<div class="card uploads-card">
  <div class="section-head">
    <h3>Subidas ({uploadList.length})</h3>
    <form
      class="inline-form upload-limit-form"
      onsubmit={(e) => {
        e.preventDefault();
        void onApplyUploadLimit();
      }}
    >
      <label class="muted" for="upload-limit-input">Límite KB/s</label>
      <input
        id="upload-limit-input"
        type="text"
        inputmode="numeric"
        bind:value={uploadLimitInput}
        placeholder="∞"
        title="Deja vacío o 0 para subida sin límite"
      />
      <button class="btn-ghost" type="submit">Aplicar</button>
    </form>
  </div>
  {#if uploadList.length === 0}
    <p class="muted">Aún no has servido ficheros a otros peers.</p>
  {:else}
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Usuario</th>
            <th>Archivo</th>
            <th>Estado</th>
            <th>Progreso</th>
          </tr>
        </thead>
        <tbody>
          {#each uploadList as item (item.key)}
            <tr>
              <td class="mono">@{item.username}</td>
              <td class="path-cell" title={item.path}>{item.path}</td>
              <td title={item.error ?? undefined}>
                <span class="status-pill">{item.status}</span>
              </td>
              <td class="progress-cell">
                <div class="bar-bg">
                  <div class="bar-fill" style={`width: ${uploadPercent(item)}%`}></div>
                </div>
                <span class="pct">{uploadPercent(item)}%</span>
                {#if item.speed > 0}
                  <span class="muted">{formatSpeed(item.speed)}</span>
                {/if}
                {#if isUploadActive(item)}
                  <button
                    class="btn-danger"
                    type="button"
                    onclick={() => onCancelUpload(item)}
                  >
                    Cancelar
                  </button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>

<div class="card downloads-card">
  <div class="section-head">
    <h3>Cola de descargas ({downloads.length})</h3>
    <div class="download-actions">
      <button class="btn-ghost" type="button" onclick={onProcessStaged}>
        Procesar staging
      </button>
      <button class="btn-ghost" disabled={loadingDownloads} onclick={onRefreshDownloads}>
        {loadingDownloads ? "Actualizando..." : "Actualizar"}
      </button>
    </div>
  </div>

  {#if downloads.length === 0}
    <p class="muted">No hay descargas activas o en historial.</p>
  {:else}
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Usuario</th>
            <th>Archivo</th>
            <th>Estado</th>
            <th>Progreso</th>
            <th></th>
          </tr>
        </thead>
        <tbody>
          {#each downloads as dl (dl.id)}
            <tr>
              <td class="mono">@{dl.soulseek_username}</td>
              <td class="path-cell" title={dl.remote_path}>{dl.remote_path}</td>
              <td>
                <span class="status-pill">{dl.status}</span>
              </td>
              <td class="progress-cell">
                <div class="bar-bg">
                  <div class="bar-fill" style={`width: ${downloadPercent(dl)}%`}></div>
                </div>
                <span class="pct">{downloadPercent(dl)}%</span>
              </td>
              <td class="cancel-cell">
                {#if dl.status === "queued" || dl.status === "downloading" || dl.status === "connecting"}
                  <button
                    class="btn-danger"
                    onclick={() => onCancelDownload(dl.id)}
                  >
                    Cancelar
                  </button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>

<style>
  .card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg);
    padding: 1rem 1.1rem;
  }

  .section-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 0.7rem;
  }

  .section-head h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.06rem;
    font-weight: 600;
    letter-spacing: 0.01em;
  }

  .inline-form {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .upload-limit-form input {
    width: 84px;
    min-width: 0;
    flex: none;
    text-align: right;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--text-primary);
    padding: 0.48rem 0.68rem;
    font-size: 0.85rem;
  }

  .upload-limit-form input:focus {
    outline: none;
    border-color: var(--accent);
  }

  button {
    cursor: pointer;
    border-radius: var(--radius-sm);
    padding: 0.48rem 0.9rem;
    font-size: 0.84rem;
    font-weight: 500;
    border: 1px solid transparent;
    transition:
      background 0.16s ease,
      border-color 0.16s ease,
      opacity 0.15s ease;
  }

  button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .btn-ghost {
    background: transparent;
    border-color: var(--border-subtle);
    color: var(--text-secondary);
  }

  .btn-ghost:hover:not(:disabled) {
    border-color: var(--border-strong);
    color: var(--text-primary);
  }

  .btn-danger {
    background: var(--danger-soft);
    border-color: rgba(214, 134, 126, 0.28);
    color: var(--danger);
    padding: 0.28rem 0.62rem;
    font-size: 0.74rem;
  }

  .btn-danger:hover:not(:disabled) {
    background: rgba(214, 134, 126, 0.22);
  }

  .download-actions {
    display: flex;
    gap: 0.4rem;
    align-items: center;
  }

  .table-wrap {
    overflow-x: auto;
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.83rem;
  }

  th,
  td {
    text-align: left;
    padding: 0.55rem 0.5rem;
    border-bottom: 1px solid var(--border-subtle);
  }

  th {
    color: var(--text-muted);
    font-weight: 600;
    font-size: 0.65rem;
    letter-spacing: 0.1em;
    text-transform: uppercase;
  }

  tbody tr:last-child td {
    border-bottom: 0;
  }

  .path-cell {
    max-width: 340px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-secondary);
  }

  .mono {
    font-family: var(--font-mono);
    font-size: 0.78rem;
  }

  .status-pill {
    padding: 0.16rem 0.5rem;
    border-radius: 999px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    font-size: 0.7rem;
    color: var(--text-secondary);
  }

  .progress-cell {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 140px;
  }

  .bar-bg {
    flex: 1;
    height: 6px;
    background: rgba(241, 229, 211, 0.12);
    border-radius: 999px;
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    border-radius: inherit;
    background: linear-gradient(90deg, #a9855a, var(--accent));
    transition: width 0.3s ease;
  }

  .pct {
    font-variant-numeric: tabular-nums;
    color: var(--text-muted);
    font-size: 0.72rem;
    width: 38px;
    text-align: right;
  }

  .muted {
    color: var(--text-secondary);
    font-size: 0.78rem;
  }
</style>
