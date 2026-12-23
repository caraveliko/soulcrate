<script lang="ts">
  import type { DiscogsRelease, DiscogsSearchResult, TrackTagRecord } from "../types";

  interface Props {
    selectedCount: number;
    selectedFiles: TrackTagRecord[];
    discogsArtist: string;
    discogsAlbum: string;
    discogsYear: string;
    discogsReleaseIdInput: string;
    discogsResults: DiscogsSearchResult[];
    selectedRelease: DiscogsRelease | null;
    discogsUseStyleAsGenre: boolean;
    discogsEmbedCover: boolean;
    discogsError: string | null;
    loading: boolean;
    onClose: () => void;
    onSearch: () => void | Promise<void>;
    onLoadReleaseById: (releaseId: number) => void | Promise<void>;
    onApply: () => void | Promise<void>;
  }

  let {
    selectedCount,
    selectedFiles,
    discogsArtist = $bindable(),
    discogsAlbum = $bindable(),
    discogsYear = $bindable(),
    discogsReleaseIdInput = $bindable(),
    discogsResults,
    selectedRelease,
    discogsUseStyleAsGenre = $bindable(),
    discogsEmbedCover = $bindable(),
    discogsError,
    loading,
    onClose,
    onSearch,
    onLoadReleaseById,
    onApply,
  }: Props = $props();
</script>

<div class="modal-backdrop">
  <div class="modal modal-wide">
    <div class="modal-header">
      <h3>Fuente Web Discogs ({selectedCount} archivo(s))</h3>
      <button class="secondary" onclick={onClose}>Cerrar</button>
    </div>

    <div class="discogs-search-row">
      <input type="text" bind:value={discogsArtist} placeholder="Artista" />
      <input type="text" bind:value={discogsAlbum} placeholder="Álbum" />
      <input type="text" bind:value={discogsYear} placeholder="Año" style="max-width: 90px;" />
      <button onclick={onSearch} disabled={loading}>Buscar</button>
      <input type="text" bind:value={discogsReleaseIdInput} placeholder="Release ID" style="max-width: 120px;" />
      <button
        class="secondary"
        onclick={() => onLoadReleaseById(Number(discogsReleaseIdInput))}
        disabled={loading}
      >
        Cargar ID
      </button>
    </div>

    {#if discogsError}
      <div class="error-line">{discogsError}</div>
    {/if}

    <div class="discogs-split">
      <div class="discogs-results">
        {#each discogsResults as hit (hit.release_id)}
          <button
            class="discogs-hit"
            class:active={selectedRelease?.release_id === hit.release_id}
            onclick={() => onLoadReleaseById(hit.release_id)}
          >
            <strong>{hit.title}</strong>
            <span>{hit.year ?? "—"} · ID {hit.release_id}</span>
          </button>
        {:else}
          <div class="empty">Busca por artista/álbum o carga un Release ID directo.</div>
        {/each}
      </div>

      <div class="discogs-detail">
        {#if selectedRelease}
          <div class="release-head">
            <div>
              <strong>{selectedRelease.artist} — {selectedRelease.title}</strong>
              <div class="cover-meta" style="text-align: left;">
                {selectedRelease.year ?? "—"} · {selectedRelease.country ?? "—"} · {selectedRelease.format ?? "—"}
              </div>
              <div class="cover-meta" style="text-align: left;">
                {selectedRelease.label ?? "—"} [{selectedRelease.catalog_number ?? "—"}]
                {#if selectedRelease.barcode} · Barcode: {selectedRelease.barcode}{/if}
              </div>
              <div class="cover-meta" style="text-align: left;">
                Géneros: {selectedRelease.genres.join(", ") || "—"} · Estilos: {selectedRelease.styles.join(", ") || "—"}
              </div>
            </div>
            {#if selectedRelease.cover_url}
              <img class="discogs-cover" src={selectedRelease.cover_url} alt="Discogs cover" />
            {/if}
          </div>

          <div class="ext-table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Pos</th>
                  <th>Archivo local</th>
                  <th>Título Discogs</th>
                  <th>Artista / Extra</th>
                </tr>
              </thead>
              <tbody>
                {#each selectedRelease.tracklist as tr, i (i)}
                  <tr>
                    <td class="mono">{tr.position}</td>
                    <td class="mono">{selectedFiles[i]?.file_name ?? "—"}</td>
                    <td>{tr.title}</td>
                    <td class="mono">
                      {tr.artist ?? selectedRelease.artist}
                      {#if tr.composer} · Comp: {tr.composer}{/if}
                      {#if tr.mix_artist} · Remix: {tr.mix_artist}{/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {:else}
          <div class="empty">Selecciona un resultado para ver su tracklist y créditos.</div>
        {/if}
      </div>
    </div>

    <div class="modal-footer">
      <div class="panel-actions">
        <label class="chk">
          <input type="checkbox" bind:checked={discogsUseStyleAsGenre} />
          Usar Style como GENRE (NAS)
        </label>
        <label class="chk">
          <input type="checkbox" bind:checked={discogsEmbedCover} />
          Embeber carátula
        </label>
      </div>
      <button class="primary" onclick={onApply} disabled={loading || !selectedRelease}>
        Aplicar etiquetas Discogs
      </button>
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

  .panel-actions {
    display: flex;
    gap: 0.35rem;
    flex-wrap: wrap;
    align-items: center;
  }

  .chk {
    display: inline-flex;
    align-items: center;
    gap: 0.38rem;
    font-size: 0.78rem;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .error-line {
    color: var(--danger);
    font-size: 0.8rem;
    background: var(--danger-soft);
    border: 1px solid rgba(217, 139, 122, 0.28);
    border-radius: var(--radius-sm);
    padding: 0.5rem 0.7rem;
  }

  .discogs-search-row {
    display: flex;
    gap: 0.45rem;
    flex-wrap: wrap;
  }

  .discogs-search-row input {
    flex: 1;
    min-width: 120px;
  }

  .discogs-split {
    display: grid;
    grid-template-columns: 270px 1fr;
    gap: 0.8rem;
    min-height: 280px;
    max-height: 52vh;
  }

  .discogs-results {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    overflow: auto;
    border-right: 1px solid var(--border-subtle);
    padding-right: 0.55rem;
  }

  .discogs-hit {
    text-align: left;
    justify-content: flex-start;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    color: var(--text-primary);
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    padding: 0.5rem 0.65rem;
    font-size: 0.79rem;
    font-weight: 500;
  }

  .discogs-hit:hover:not(:disabled) {
    background: var(--bg-elevated);
    border-color: var(--border-strong);
  }

  .discogs-hit.active {
    border-color: rgba(201, 160, 106, 0.55);
    background: var(--accent-soft);
  }

  .discogs-hit span {
    color: var(--text-secondary);
    font-size: 0.71rem;
  }

  .discogs-detail {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    overflow: auto;
  }

  .release-head {
    display: flex;
    justify-content: space-between;
    gap: 0.85rem;
  }

  .cover-meta {
    font-size: 0.71rem;
    color: var(--text-muted);
    margin-top: 0.25rem;
  }

  .discogs-cover {
    width: 84px;
    height: 84px;
    object-fit: cover;
    border-radius: 8px;
    border: 1px solid var(--border-subtle);
    flex-shrink: 0;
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

  .empty {
    text-align: center;
    color: var(--text-muted);
    padding: 1.5rem;
  }
</style>
