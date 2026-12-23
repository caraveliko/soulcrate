<script lang="ts">
  import type { AlbumSearchGroup } from "../types";
  import { formatMb, formatSpeed } from "./format";

  interface Props {
    searchQuery: string;
    searching: boolean;
    activeSearchId: string | null;
    searchResults: AlbumSearchGroup[];
    enqueuingKey: string | null;
    onSearch: () => void | Promise<void>;
    onEnqueueAlbum: (group: AlbumSearchGroup) => void | Promise<void>;
  }

  let {
    searchQuery = $bindable(),
    searching,
    activeSearchId,
    searchResults,
    enqueuingKey,
    onSearch,
    onEnqueueAlbum,
  }: Props = $props();

  let expandedFolders = $state<Record<string, boolean>>({});

  function groupKey(group: AlbumSearchGroup): string {
    return `${group.username}::${group.folder}`;
  }

  function toggleExpand(group: AlbumSearchGroup) {
    const key = groupKey(group);
    expandedFolders = { ...expandedFolders, [key]: !expandedFolders[key] };
  }
</script>

<div class="card search-bar">
  <form
    class="search-form"
    onsubmit={(e) => {
      e.preventDefault();
      void onSearch();
    }}
  >
    <input
      type="search"
      bind:value={searchQuery}
      placeholder="Buscar artista, álbum o sello (ej. Boards of Canada Music Has the Right to Children flac)..."
    />
    <button class="btn-primary" type="submit" disabled={!searchQuery.trim()}>
      {searching ? "Buscando..." : "Buscar álbumes"}
    </button>
  </form>
</div>

{#if searchResults.length > 0}
  <div class="results-section">
    <div class="section-head">
      <h3>Resultados agrupados por álbum ({searchResults.length})</h3>
    </div>
    <div class="album-grid">
      {#each searchResults as group (groupKey(group))}
        {@const key = groupKey(group)}
        {@const isExpanded = !!expandedFolders[key]}
        <article class="album-card">
          <div class="album-card-top">
            <div class="album-meta">
              <div class="folder-title" title={group.folder}>{group.folder}</div>
              <div class="peer-line">
                <span class="peer-name">@{group.username}</span>
                <span class="pill" class:lossless={group.is_lossless}>
                  {group.is_lossless ? "Lossless" : "Lossy"}
                </span>
                <span class="pill" class:open={group.free_slots}>
                  {group.free_slots ? "Slot libre" : `Cola ${group.queue_length}`}
                </span>
                <span class="muted">{formatSpeed(group.avg_speed_bps)}</span>
                <span class="muted">{group.files.length} pistas · {formatMb(group.total_size_bytes)}</span>
                <span class="score">Score {group.score}</span>
              </div>
            </div>
            <div class="album-actions">
              <button class="btn-ghost" type="button" onclick={() => toggleExpand(group)}>
                {isExpanded ? "Ocultar" : "Ver pistas"}
              </button>
              <button
                class="btn-primary"
                disabled={enqueuingKey === key}
                onclick={() => onEnqueueAlbum(group)}
              >
                {enqueuingKey === key ? "Encolando..." : "Descargar álbum"}
              </button>
            </div>
          </div>

          {#if isExpanded}
            <ul class="track-list">
              {#each group.files as file (file.path)}
                <li>
                  <span class="track-path">{file.path}</span>
                  <span class="track-info">
                    {file.extension.toUpperCase()}
                    {file.bitrate_kbps ? ` · ${file.bitrate_kbps} kbps` : ""}
                    · {formatMb(file.size_bytes)}
                  </span>
                </li>
              {/each}
            </ul>
          {/if}
        </article>
      {/each}
    </div>
  </div>
{:else if activeSearchId && !searching}
  <div class="empty-state">No se encontraron álbumes para "{searchQuery}".</div>
{/if}

<style>
  .card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg);
    padding: 1rem 1.1rem;
  }

  .search-form {
    display: flex;
    gap: 0.6rem;
  }

  .search-form input {
    flex: 1;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--text-primary);
    padding: 0.48rem 0.68rem;
    font-size: 0.85rem;
  }

  .search-form input:focus {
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

  .btn-primary {
    background: var(--accent);
    color: var(--accent-contrast);
  }

  .btn-primary:hover:not(:disabled) {
    background: var(--accent-hover);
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

  .album-grid {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .album-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 0.9rem 1rem;
    transition:
      border-color 0.18s ease,
      background 0.18s ease;
  }

  .album-card:hover {
    border-color: var(--border-strong);
  }

  .album-card-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    flex-wrap: wrap;
  }

  .album-meta {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    min-width: 0;
    flex: 1;
  }

  .folder-title {
    font-weight: 600;
    font-size: 0.92rem;
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .peer-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.45rem;
    font-size: 0.76rem;
  }

  .peer-name {
    color: var(--accent);
    font-weight: 600;
  }

  .pill {
    padding: 0.16rem 0.5rem;
    border-radius: 999px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    color: var(--text-secondary);
    font-size: 0.68rem;
    font-weight: 600;
    letter-spacing: 0.03em;
  }

  .pill.lossless {
    background: var(--ok-soft);
    border-color: rgba(147, 184, 157, 0.28);
    color: var(--ok);
  }

  .pill.open {
    background: var(--accent-soft);
    border-color: rgba(201, 160, 106, 0.3);
    color: var(--accent);
  }

  .score {
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }

  .album-actions {
    display: flex;
    gap: 0.5rem;
  }

  .track-list {
    margin: 0.75rem 0 0;
    padding: 0.65rem 0 0;
    border-top: 1px solid var(--border-subtle);
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .track-list li {
    display: flex;
    justify-content: space-between;
    gap: 0.75rem;
    font-size: 0.76rem;
    color: var(--text-secondary);
  }

  .track-path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .track-info {
    color: var(--text-muted);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }

  .muted {
    color: var(--text-secondary);
    font-size: 0.78rem;
  }

  .empty-state {
    text-align: center;
    padding: 2.25rem 1.5rem;
    border: 1px dashed var(--border-strong);
    border-radius: var(--radius-lg);
    background: rgba(27, 23, 18, 0.5);
    color: var(--text-secondary);
    font-size: 0.87rem;
  }
</style>
