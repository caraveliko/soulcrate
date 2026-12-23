<script lang="ts">
  import { runConversion } from "./api";
  import Icon from "./Icon.svelte";
  import type { ConversionReport, RunConversionRequest } from "./types";

  let inputFilesText = $state("");
  let outputDir = $state("");
  let targetFormat = $state<RunConversionRequest["target_format"]>("mp3");
  let bitrateKbps = $state("320");
  let policy = $state<RunConversionRequest["lossy_to_lossless_policy"]>("block");
  let running = $state(false);
  let errorMsg = $state("");
  let report = $state<ConversionReport | null>(null);

  async function handleRun() {
    const inputs = inputFilesText
      .split("\n")
      .map((l) => l.trim())
      .filter(Boolean);
    if (inputs.length === 0 || !outputDir.trim()) {
      errorMsg = "Indica al menos un archivo de entrada y la carpeta de salida.";
      return;
    }

    running = true;
    errorMsg = "";
    report = null;
    try {
      const br = bitrateKbps.trim() ? Number(bitrateKbps.trim()) : null;
      report = await runConversion({
        input_files: inputs,
        output_dir: outputDir.trim(),
        target_format: targetFormat,
        bitrate_kbps: br && !Number.isNaN(br) ? br : null,
        lossy_to_lossless_policy: policy,
      });
    } catch (e) {
      errorMsg = String(e);
    } finally {
      running = false;
    }
  }
</script>

<section class="converter-view">
  <header class="view-head">
    <div>
      <p class="eyebrow">Herramientas</p>
      <h2 class="view-title">Conversor FFmpeg</h2>
      <p class="view-sub">
        Transcodificación por lotes preservando metadatos y carátulas, con guardia anti lossy → lossless.
      </p>
    </div>
  </header>

  <div class="form-card">
    <label class="field">
      <span>Archivos de entrada (una ruta absoluta por línea)</span>
      <textarea rows="5" bind:value={inputFilesText} placeholder="/ruta/01 - pista.flac"></textarea>
    </label>

    <div class="grid-row">
      <label class="field">
        <span>Carpeta de salida</span>
        <input type="text" bind:value={outputDir} placeholder="/ruta/salida" />
      </label>

      <label class="field">
        <span>Formato destino</span>
        <select bind:value={targetFormat}>
          <option value="mp3">MP3</option>
          <option value="flac">FLAC</option>
          <option value="opus">OPUS</option>
          <option value="aac">AAC</option>
          <option value="wav">WAV</option>
        </select>
      </label>

      <label class="field">
        <span>Bitrate (kbps, lossy)</span>
        <input type="text" bind:value={bitrateKbps} placeholder="320" />
      </label>

      <label class="field">
        <span>Guardia lossy → lossless</span>
        <select bind:value={policy}>
          <option value="block">Bloquear</option>
          <option value="warn">Advertir</option>
          <option value="allow">Permitir</option>
        </select>
      </label>
    </div>

    <div class="actions">
      <button onclick={handleRun} disabled={running}>
        <Icon name="sliders" size={15} />
        {running ? "Convirtiendo…" : "Ejecutar conversión"}
      </button>
    </div>

    {#if errorMsg}
      <div class="err">{errorMsg}</div>
    {/if}

    {#if report}
      <div class="rep-box">
        <div class="rep-head">
          <span class="rep-icon"><Icon name="check" size={16} /></span>
          <strong>Conversión completada</strong>
          <span class="badge">{report.output_files.length} archivo(s)</span>
        </div>
        {#each report.warnings as w (w)}
          <div class="warn">{w}</div>
        {/each}
        <div class="out-list">
          {#each report.output_files as f (f)}
            <div class="mono out-file">{f}</div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</section>

<style>
  .converter-view {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .form-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 1.15rem 1.2rem;
    display: flex;
    flex-direction: column;
    gap: 1rem;
    box-shadow: var(--shadow-sm);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    min-width: 0;
  }

  .field span {
    font-size: 0.66rem;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .field textarea,
  .field input,
  .field select {
    width: 100%;
  }

  .grid-row {
    display: grid;
    grid-template-columns: 2fr 1fr 1fr 1fr;
    gap: 0.75rem;
  }

  @media (max-width: 900px) {
    .grid-row {
      grid-template-columns: 1fr 1fr;
    }
  }

  .actions {
    display: flex;
    justify-content: flex-end;
  }

  .err {
    color: var(--danger);
    font-size: 0.82rem;
    background: var(--danger-soft);
    border: 1px solid rgba(217, 139, 122, 0.3);
    border-radius: var(--radius-sm);
    padding: 0.55rem 0.75rem;
  }

  .rep-box {
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 0.85rem 0.95rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .rep-head {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    flex-wrap: wrap;
  }

  .rep-head strong {
    font-family: var(--font-display);
    font-size: 1.02rem;
    font-weight: 600;
  }

  .rep-icon {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--ok-soft);
    color: var(--ok);
  }

  .warn {
    color: var(--warn);
    font-size: 0.78rem;
  }

  .out-list {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    margin-top: 0.15rem;
  }

  .out-file {
    font-size: 0.75rem;
    color: var(--ok);
    overflow-wrap: anywhere;
  }
</style>
