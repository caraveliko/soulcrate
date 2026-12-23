<script lang="ts">
  import type { ConvertMode, ConvertPreviewItem } from "../types";

  interface Props {
    selectedCount: number;
    convertMode: ConvertMode;
    convertPattern: string;
    convertTargetField: string;
    convertBaseDir: string;
    convertPreviewItems: ConvertPreviewItem[];
    convertError: string | null;
    loading: boolean;
    presets: Record<ConvertMode, Array<{ label: string; pattern: string }>>;
    onClose: () => void;
    onSwitchMode: (mode: ConvertMode) => void;
    onPreview: () => void | Promise<void>;
    onApply: () => void | Promise<void>;
  }

  let {
    selectedCount,
    convertMode,
    convertPattern = $bindable(),
    convertTargetField = $bindable(),
    convertBaseDir = $bindable(),
    convertPreviewItems = $bindable(),
    convertError,
    loading,
    presets,
    onClose,
    onSwitchMode,
    onPreview,
    onApply,
  }: Props = $props();
</script>

<div class="modal-backdrop">
  <div class="modal modal-wide">
    <div class="modal-header">
      <h3>Conversores ({selectedCount} archivo(s))</h3>
      <button class="secondary" onclick={onClose}>Cerrar</button>
    </div>

    <div class="mode-tabs">
      <button
        class={convertMode === "tag_to_filename" ? "primary" : "secondary"}
        onclick={() => onSwitchMode("tag_to_filename")}
      >
        Tag → Archivo
      </button>
      <button
        class={convertMode === "filename_to_tag" ? "primary" : "secondary"}
        onclick={() => onSwitchMode("filename_to_tag")}
      >
        Archivo → Tag
      </button>
      <button
        class={convertMode === "tag_to_tag" ? "primary" : "secondary"}
        onclick={() => onSwitchMode("tag_to_tag")}
      >
        Tag → Tag
      </button>
    </div>

    <div class="presets-row">
      {#each presets[convertMode] as preset (preset.label)}
        <button
          class="secondary chip"
          onclick={() => {
            convertPattern = preset.pattern;
            convertPreviewItems = [];
          }}
        >
          {preset.label}
        </button>
      {/each}
    </div>

    <div class="conv-inputs">
      <label class="field-row">
        <span>Patrón / Format string</span>
        <input type="text" bind:value={convertPattern} />
      </label>
      {#if convertMode === "tag_to_tag"}
        <label class="field-row">
          <span>Campo destino</span>
          <input type="text" bind:value={convertTargetField} placeholder="TITLE, GENRE, Style..." />
        </label>
      {:else if convertMode === "tag_to_filename"}
        <label class="field-row">
          <span>Carpeta base (opcional; por defecto la carpeta actual)</span>
          <input type="text" bind:value={convertBaseDir} placeholder="/ruta/base/biblioteca" />
        </label>
      {/if}
    </div>

    {#if convertError}
      <div class="error-line">{convertError}</div>
    {/if}

    <div class="ext-table-wrap">
      <table>
        <thead>
          <tr>
            <th>Origen</th>
            <th>Resultado</th>
            <th>Estado</th>
          </tr>
        </thead>
        <tbody>
          {#each convertPreviewItems as item (item.file_path)}
            <tr>
              <td class="mono">{item.file_path.split("/").pop()}</td>
              <td class="mono">
                {#if item.new_path}
                  {item.new_path}
                {:else}
                  {Object.entries(item.set_fields)
                    .map(([k, v]) => `${k}=${v}`)
                    .join(" · ") || "—"}
                {/if}
              </td>
              <td>
                {#if item.warning}
                  <span class="warn">{item.warning}</span>
                {:else if item.matched}
                  <span class="ok">OK</span>
                {:else}
                  <span class="warn">Sin coincidencia</span>
                {/if}
              </td>
            </tr>
          {:else}
            <tr>
              <td colspan="3" class="empty">Pulsa "Vista previa" para ver el resultado antes de aplicar.</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    <div class="modal-footer">
      <button class="secondary" onclick={onPreview} disabled={loading}>Vista previa</button>
      <button class="primary" onclick={onApply} disabled={loading}>Aplicar conversión</button>
    </div>
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(8, 6, 4, 0.72);
    backdrop-filter: blur(6px);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 50;
    animation: modal-fade 0.16s ease;
  }

  @keyframes modal-fade {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  .modal {
    background: linear-gradient(180deg, #211c16 0%, var(--bg-surface) 30%);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    width: min(760px, 92vw);
    max-height: 84vh;
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    padding: 1.15rem 1.2rem;
    box-shadow: var(--shadow-lg);
    animation: modal-pop 0.18s ease;
  }

  .modal-wide {
    width: min(940px, 95vw);
  }

  @keyframes modal-pop {
    from {
      transform: translateY(10px) scale(0.99);
      opacity: 0;
    }
    to {
      transform: translateY(0) scale(1);
      opacity: 1;
    }
  }

  .modal-header,
  .modal-footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.65rem;
    flex-wrap: wrap;
  }

  .modal-header h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.16rem;
    font-weight: 600;
    letter-spacing: 0.01em;
  }

  .mode-tabs {
    display: inline-flex;
    align-self: flex-start;
    padding: 3px;
    gap: 2px;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: 999px;
    flex-wrap: wrap;
  }

  .mode-tabs button {
    background: transparent;
    border: 0;
    color: var(--text-secondary);
    padding: 0.34rem 0.8rem;
    border-radius: 999px;
    font-size: 0.75rem;
    font-weight: 600;
  }

  .mode-tabs button:hover:not(:disabled) {
    background: transparent;
    color: var(--text-primary);
  }

  .mode-tabs button.primary {
    background: var(--accent);
    color: var(--accent-contrast);
  }

  .mode-tabs button.primary:hover:not(:disabled) {
    background: var(--accent-hover);
  }

  .presets-row {
    display: flex;
    gap: 0.45rem;
    flex-wrap: wrap;
  }

  .chip {
    font-size: 0.74rem;
    padding: 0.3rem 0.62rem;
  }

  .conv-inputs {
    display: grid;
    grid-template-columns: 2fr 1fr;
    gap: 0.7rem;
  }

  .field-row {
    display: flex;
    flex-direction: column;
    gap: 0.22rem;
  }

  .field-row span {
    font-size: 0.66rem;
    color: var(--text-muted);
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }

  .error-line {
    color: var(--danger);
    font-size: 0.8rem;
    background: var(--danger-soft);
    border: 1px solid rgba(217, 139, 122, 0.28);
    border-radius: var(--radius-sm);
    padding: 0.5rem 0.7rem;
  }

  .ext-table-wrap {
    overflow: auto;
    max-height: 48vh;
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

  .mono {
    font-family: var(--font-mono);
    font-size: 0.74rem;
  }

  .ok {
    color: var(--ok);
  }

  .warn {
    color: var(--warn);
  }

  .empty {
    text-align: center;
    color: var(--text-muted);
    padding: 1.5rem;
  }
</style>
