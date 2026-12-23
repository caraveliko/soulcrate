<script lang="ts">
  import type { BatchTagPreview } from "../types";

  let {
    preview,
    busy = false,
    onApply,
    onCancel,
  }: {
    preview: BatchTagPreview;
    busy?: boolean;
    onApply: () => void;
    onCancel: () => void;
  } = $props();

  const warned = $derived(preview.items.filter((item) => item.warning !== null).length);
</script>

<div class="overlay" role="presentation" onclick={onCancel}>
  <div
    class="modal"
    role="dialog"
    tabindex="-1"
    aria-modal="true"
    aria-label="Previsualización de correcciones"
    onclick={(event) => event.stopPropagation()}
    onkeydown={(event) => {
      if (event.key === "Escape") onCancel();
    }}
  >
    <header>
      <h3>Correcciones propuestas</h3>
      <p>
        {preview.file_count} fichero{preview.file_count === 1 ? "" : "s"} ·
        {warned > 0 ? `${warned} con avisos · ` : ""}nada se escribe hasta que confirmes
      </p>
    </header>

    <div class="items">
      {#each preview.items as item (item.file_path)}
        <article class="item">
          <span class="file" title={item.file_path}>{item.file_path}</span>
          {#if item.warning}
            <p class="warning">⚠ {item.warning}</p>
          {/if}
          <table>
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
        </article>
      {:else}
        <p class="empty">No hay cambios que aplicar.</p>
      {/each}
    </div>

    <footer>
      <button type="button" class="secondary" onclick={onCancel} disabled={busy}>
        Cancelar
      </button>
      <button
        type="button"
        class="primary"
        onclick={onApply}
        disabled={busy || preview.items.length === 0}
      >
        {busy ? "Aplicando…" : `Aplicar a ${preview.file_count} fichero${preview.file_count === 1 ? "" : "s"}`}
      </button>
    </footer>
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 80;
    display: grid;
    place-items: center;
    padding: 24px;
    background: rgb(0 0 0 / 55%);
  }

  .modal {
    display: flex;
    flex-direction: column;
    width: min(760px, 100%);
    max-height: min(80vh, 720px);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    color: var(--text);
  }

  header {
    padding: 14px 16px 10px;
    border-bottom: 1px solid var(--border);
  }

  h3 { margin: 0 0 4px; font-size: 16px; }
  header p { margin: 0; color: var(--muted); font-size: 12.5px; }

  .items {
    overflow-y: auto;
    padding: 12px 16px;
    display: grid;
    gap: 12px;
  }

  .item {
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 10px 12px;
    background: var(--bg);
  }

  .file {
    display: block;
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    margin-bottom: 6px;
  }

  .warning { margin: 0 0 6px; color: var(--yellow); font-size: 12px; }

  table { width: 100%; border-collapse: collapse; font-size: 12.5px; }
  th {
    text-align: left;
    color: var(--muted);
    font-weight: 500;
    padding: 3px 6px;
    border-bottom: 1px solid var(--border);
  }
  td { padding: 4px 6px; border-bottom: 1px solid var(--border); vertical-align: top; }
  tr:last-child td { border-bottom: none; }
  .field { font-family: var(--mono); font-size: 11.5px; white-space: nowrap; }
  .before { color: var(--red); word-break: break-word; }
  .after { color: var(--green); word-break: break-word; }

  .empty { color: var(--muted); font-size: 13px; }

  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 12px 16px;
    border-top: 1px solid var(--border);
  }

  button {
    padding: 8px 14px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    font-size: 13px;
    cursor: pointer;
  }
  button:disabled { opacity: 0.5; cursor: not-allowed; }
  .secondary { background: transparent; color: var(--text); }
  .primary { background: var(--accent); border-color: var(--accent); color: var(--bg); font-weight: 600; }
</style>
