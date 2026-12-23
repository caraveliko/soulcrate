<script lang="ts">
  import type { TagAction, TrackTagRecord } from "../types";
  import { settingsStore } from "../stores/settings.svelte";
  import {
    downloadExport,
    loadActionGroups,
    renderExport,
    saveActionGroups,
    type ActionGroupPreset,
    type ExportFormat,
  } from "./exportUtils";

  interface Props {
    files: TrackTagRecord[];
    baseDir?: string;
    onClose: () => void;
    onRunActions: (actions: TagAction[], groupName: string) => void;
  }

  let { files, baseDir = "", onClose, onRunActions }: Props = $props();

  let activeTab = $state<"export" | "groups">("export");
  let format = $state<ExportFormat>("csv");
  let filename = $state("soulcrate-export.csv");
  let pattern = $state("%track% - %artist% - %title% [%year%]");
  let writeBom = $state(settingsStore.value.library.playlistWriteUtf8Bom);
  let extendedM3u = $state(settingsStore.value.library.playlistExtendedM3u);
  let relativePaths = $state(settingsStore.value.library.playlistRelativePaths);
  let copiedMsg = $state("");

  let groups = $state<ActionGroupPreset[]>(loadActionGroups());
  let newGroupName = $state("");
  let newGroupDesc = $state("");

  const previewText = $derived.by(() => {
    const text = renderExport(files, {
      format,
      pattern,
      writeBom,
      extendedM3u,
      relativePaths,
      baseDir,
    });
    const lines = text.split("\n");
    return lines.slice(0, 18).join("\n") + (lines.length > 18 ? `\n... (${lines.length - 18} líneas más)` : "");
  });

  function changeFormat(next: ExportFormat) {
    format = next;
    filename = `soulcrate-export.${next}`;
  }

  function handleDownload() {
    const content = renderExport(files, {
      format,
      pattern,
      writeBom,
      extendedM3u,
      relativePaths,
      baseDir,
    });
    downloadExport(filename.trim() || `soulcrate-export.${format}`, content, format, writeBom);
    copiedMsg = `Archivo ${filename} descargado.`;
  }

  async function handleCopy() {
    const content = renderExport(files, {
      format,
      pattern,
      writeBom,
      extendedM3u,
      relativePaths,
      baseDir,
    });
    try {
      await navigator.clipboard.writeText(content);
      copiedMsg = "Copiado al portapapeles.";
    } catch {
      copiedMsg = "No se pudo copiar al portapapeles.";
    }
  }

  function toggleGroup(id: string) {
    const g = groups.find((x) => x.id === id);
    if (!g) return;
    g.enabled = !g.enabled;
    saveActionGroups(groups);
  }

  function deleteGroup(id: string) {
    groups = groups.filter((x) => x.id !== id);
    saveActionGroups(groups);
  }

  function duplicateGroup(g: ActionGroupPreset) {
    groups = [
      ...groups,
      {
        id: `grp_${Date.now()}`,
        name: `${g.name} (copia)`,
        description: g.description,
        enabled: false,
        actions: JSON.parse(JSON.stringify(g.actions)) as TagAction[],
      },
    ];
    saveActionGroups(groups);
  }

  function addCustomGroup() {
    const name = newGroupName.trim();
    if (!name) return;
    groups = [
      ...groups,
      {
        id: `grp_${Date.now()}`,
        name,
        description: newGroupDesc.trim() || "Grupo de acciones personalizado.",
        enabled: true,
        actions: [{ type: "case_conversion", field: "TITLE", mode: "title" }],
      },
    ];
    newGroupName = "";
    newGroupDesc = "";
    saveActionGroups(groups);
  }

  function runEnabledGroups() {
    const active = groups.filter((g) => g.enabled);
    if (active.length === 0) {
      copiedMsg = "Activa al menos un grupo de acciones.";
      return;
    }
    const merged = active.flatMap((g) => g.actions);
    const label = active.map((g) => g.name).join(" + ");
    onRunActions(merged, label);
    onClose();
  }
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Exportar y grupos de acciones">
  <div class="modal-card">
    <header class="modal-head">
      <div>
        <h3>Exportar y grupos de acciones ({files.length} archivos)</h3>
        <div class="tab-bar">
          <button
            type="button"
            class:active={activeTab === "export"}
            onclick={() => (activeTab = "export")}
          >
            Plantillas de exportación
          </button>
          <button
            type="button"
            class:active={activeTab === "groups"}
            onclick={() => (activeTab = "groups")}
          >
            Grupos de acciones
          </button>
        </div>
      </div>
      <button type="button" class="secondary" onclick={onClose}>Cerrar</button>
    </header>

    {#if activeTab === "export"}
      <div class="controls-grid">
        <label>
          <span>Formato</span>
          <select value={format} onchange={(e) => changeFormat((e.currentTarget as HTMLSelectElement).value as ExportFormat)}>
            <option value="csv">CSV (hoja de cálculo)</option>
            <option value="json">JSON (estructurado)</option>
            <option value="html">HTML (informe visual)</option>
            <option value="txt">TXT (lista personalizada)</option>
            <option value="m3u8">M3U8 (playlist)</option>
          </select>
        </label>
        <label>
          <span>Nombre de archivo</span>
          <input type="text" bind:value={filename} />
        </label>
      </div>

      {#if format === "txt"}
        <label class="full-row">
          <span>Patrón por línea</span>
          <input type="text" class="mono" bind:value={pattern} />
        </label>
      {/if}

      <div class="toggles">
        <label><input type="checkbox" bind:checked={writeBom} /> Escribir UTF-8 BOM</label>
        {#if format === "m3u8"}
          <label><input type="checkbox" bind:checked={extendedM3u} /> Info extendida (#EXTINF)</label>
          <label><input type="checkbox" bind:checked={relativePaths} /> Rutas relativas</label>
        {/if}
      </div>

      <pre class="preview mono">{previewText}</pre>

      <div class="modal-foot">
        <span class="msg">{copiedMsg}</span>
        <div class="btns">
          <button type="button" class="secondary" onclick={handleCopy}>Copiar</button>
          <button type="button" onclick={handleDownload}>Descargar archivo</button>
        </div>
      </div>
    {:else}
      <div class="groups-list">
        {#each groups as g (g.id)}
          <div class="group-row" class:enabled={g.enabled}>
            <input type="checkbox" checked={g.enabled} onchange={() => toggleGroup(g.id)} />
            <div class="g-info">
              <strong>{g.name}</strong>
              <small>{g.description} ({g.actions.length} paso(s))</small>
            </div>
            <div class="g-btns">
              <button type="button" class="secondary" onclick={() => duplicateGroup(g)}>Duplicar</button>
              <button type="button" class="danger" onclick={() => deleteGroup(g.id)}>Quitar</button>
            </div>
          </div>
        {/each}
      </div>

      <div class="add-row">
        <input type="text" placeholder="Nuevo grupo..." bind:value={newGroupName} />
        <input type="text" placeholder="Descripción opcional" bind:value={newGroupDesc} />
        <button type="button" class="secondary" onclick={addCustomGroup}>Añadir</button>
      </div>

      <div class="modal-foot">
        <span class="msg">{copiedMsg}</span>
        <button type="button" onclick={runEnabledGroups}>Ejecutar grupos activados</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.62);
    display: grid;
    place-items: center;
    z-index: 60;
    padding: 1rem;
  }

  .modal-card {
    width: min(760px, 96vw);
    max-height: 88vh;
    overflow: auto;
    background: var(--bg-surface);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    padding: 1.15rem 1.3rem;
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
    box-shadow: var(--shadow-lg);
  }

  .modal-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 1rem;
  }

  .modal-head h3 {
    margin: 0 0 0.5rem;
    font-size: 1rem;
  }

  .tab-bar {
    display: flex;
    gap: 0.4rem;
  }

  .tab-bar button {
    background: var(--bg-elevated);
    color: var(--text-secondary);
    border: 1px solid var(--border-subtle);
    padding: 0.3rem 0.7rem;
    font-size: 0.78rem;
  }

  .tab-bar button.active {
    background: var(--accent-soft);
    color: var(--accent);
    border-color: var(--accent);
  }

  .controls-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.75rem;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 0.28rem;
    font-size: 0.8rem;
    color: var(--text-secondary);
  }

  input[type="text"],
  select {
    background: var(--bg-inset);
    color: var(--text-primary);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    padding: 0.42rem 0.6rem;
    font: inherit;
    font-size: 0.82rem;
  }

  .toggles {
    display: flex;
    flex-wrap: wrap;
    gap: 1rem;
  }

  .toggles label {
    flex-direction: row;
    align-items: center;
    gap: 0.4rem;
    color: var(--text-primary);
  }

  .preview {
    margin: 0;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 0.75rem;
    font-size: 0.75rem;
    max-height: 220px;
    overflow: auto;
    color: var(--text-secondary);
  }

  .groups-list {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .group-row {
    display: grid;
    grid-template-columns: 22px 1fr auto;
    align-items: center;
    gap: 0.65rem;
    padding: 0.6rem 0.75rem;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }

  .group-row.enabled {
    border-color: var(--accent);
  }

  .g-info {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .g-info small {
    color: var(--text-muted);
    font-size: 0.76rem;
  }

  .g-btns,
  .btns {
    display: flex;
    gap: 0.4rem;
  }

  .add-row {
    display: grid;
    grid-template-columns: 1fr 1.2fr auto;
    gap: 0.5rem;
  }

  .modal-foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    padding-top: 0.5rem;
    border-top: 1px solid var(--border-subtle);
  }

  .msg {
    font-size: 0.78rem;
    color: var(--ok);
  }

  .mono {
    font-family: var(--font-mono);
  }

  button.secondary {
    background: var(--bg-elevated);
    color: var(--text-primary);
    border: 1px solid var(--border-strong);
  }

  button.danger {
    background: var(--danger-soft);
    color: var(--danger);
    border: 1px solid var(--danger);
  }
</style>
