<script lang="ts">
  import { fetchAlbumCover, getAlbumCoverUrl } from "../api";
  import Icon from "../Icon.svelte";
  import type { AlbumWithTracks } from "../types";

  interface Props {
    selectedAlbum: AlbumWithTracks;
    brokenCovers: Set<string>;
    coverVersions?: Record<string, number>;
    onCoverBroken: (albumId: string) => void;
    onCoverUpdated?: (albumId: string, version: number) => void;
    onClose: () => void;
    onPlayAlbum: (albumId: string, startIndex: number) => void | Promise<void>;
    onOpenInEditor: (filePaths: string[]) => void;
  }

  let {
    selectedAlbum,
    brokenCovers,
    coverVersions = {},
    onCoverBroken,
    onCoverUpdated,
    onClose,
    onPlayAlbum,
    onOpenInEditor,
  }: Props = $props();

  let fetchingCover = $state(false);
  let coverStatus = $state("");

  async function handleFetchCover() {
    fetchingCover = true;
    coverStatus = "";
    try {
      const found = await fetchAlbumCover(selectedAlbum.album.id, true);
      if (found) {
        onCoverUpdated?.(selectedAlbum.album.id, Date.now());
        coverStatus = "Portada guardada en caché.";
      } else {
        coverStatus = "No se encontró portada online.";
      }
    } catch (e) {
      coverStatus = `Error: ${String(e)}`;
    } finally {
      fetchingCover = false;
    }
  }

  function fmtDur(ms: number): string {
    const s = Math.floor(ms / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }

  function coverTheme(id: string): string {
    let hash = 0;
    for (let i = 0; i < id.length; i += 1) {
      hash = (hash * 31 + id.charCodeAt(i)) | 0;
    }
    const hue = Math.abs(hash) % 360;
    return `background: linear-gradient(135deg, hsl(${hue} 28% 22%), hsl(${(hue + 35) % 360} 22% 14%));`;
  }

  function coverInitials(title: string, artist: string): string {
    const a = (artist.trim()[0] ?? "").toUpperCase();
    const t = (title.trim()[0] ?? "").toUpperCase();
    return `${a}${t}` || "♪";
  }
</script>

<div
  class="drawer-backdrop"
  role="presentation"
  onclick={(e) => {
    if (e.target === e.currentTarget) onClose();
  }}
>
  <div
    class="album-drawer"
    role="dialog"
    aria-modal="true"
    aria-label={selectedAlbum.album.title}
  >
    <div class="drawer-hero">
      {#if !brokenCovers.has(selectedAlbum.album.id)}
        <div class="drawer-cover">
          <img
            src={getAlbumCoverUrl(
              selectedAlbum.album.id,
              300,
              coverVersions[selectedAlbum.album.id],
            )}
            alt={selectedAlbum.album.title}
            onerror={() => onCoverBroken(selectedAlbum.album.id)}
          />
        </div>
      {:else}
        <div class="drawer-cover cover-fallback" style={coverTheme(selectedAlbum.album.id)}>
          <div class="mini-vinyl" aria-hidden="true"></div>
        </div>
      {/if}
      <div class="drawer-info">
        <p class="eyebrow">Álbum</p>
        <h3>{selectedAlbum.album.title}</h3>
        <div class="drawer-sub">
          <span>{selectedAlbum.album.album_artist} · {selectedAlbum.album.year ?? "—"} ·</span>
          <span class="badge" class:lossless={selectedAlbum.album.is_lossless}>
            {selectedAlbum.album.format}
          </span>
        </div>
        {#if selectedAlbum.album.label || selectedAlbum.album.catalog_number}
          <div class="drawer-label">
            {selectedAlbum.album.label ?? ""}
            {selectedAlbum.album.catalog_number ? `[${selectedAlbum.album.catalog_number}]` : ""}
          </div>
        {/if}
      </div>
      <button
        class="close-btn"
        aria-label="Cerrar"
        title="Cerrar"
        onclick={onClose}
      >
        <Icon name="x" size={16} />
      </button>
    </div>

    <div class="drawer-actions">
      <button onclick={() => onPlayAlbum(selectedAlbum.album.id, 0)}>
        <Icon name="play" size={13} filled />
        Reproducir álbum
      </button>
      <button
        class="secondary"
        disabled={fetchingCover}
        onclick={() => void handleFetchCover()}
      >
        <Icon name="search" size={14} />
        {fetchingCover ? "Buscando…" : "Buscar portada"}
      </button>
      <button
        class="secondary"
        onclick={() => {
          const paths = selectedAlbum.tracks.map((t) => t.file_path);
          onClose();
          onOpenInEditor(paths);
        }}
      >
        <Icon name="edit" size={14} />
        Abrir en Editor de Tags
      </button>
    </div>
    {#if coverStatus}
      <p class="cover-status">{coverStatus}</p>
    {/if}
    <div class="tracklist">
      {#each selectedAlbum.tracks as tr, idx (tr.id)}
        <button
          class="track-row"
          onclick={() => onPlayAlbum(selectedAlbum.album.id, idx)}
        >
          <span class="mono num">{String(tr.track_number).padStart(2, "0")}</span>
          <span class="tr-title">{tr.title}</span>
          <span class="mono dur">{fmtDur(tr.duration_ms)}</span>
        </button>
      {/each}
    </div>
  </div>
</div>

<style>
  .drawer-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(8, 6, 4, 0.66);
    backdrop-filter: blur(5px);
    display: flex;
    justify-content: flex-end;
    z-index: 40;
    animation: fade-in 0.18s ease;
  }

  .album-drawer {
    width: min(480px, 94vw);
    height: 100%;
    background: linear-gradient(180deg, #211c16 0%, var(--bg-surface) 34%);
    border-left: 1px solid var(--border-strong);
    padding: 1.35rem 1.35rem 1.5rem;
    display: flex;
    flex-direction: column;
    gap: 1rem;
    overflow-y: auto;
    box-shadow: var(--shadow-lg);
    animation: slide-in 0.22s ease;
  }

  @keyframes fade-in {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  @keyframes slide-in {
    from {
      transform: translateX(28px);
      opacity: 0.6;
    }
    to {
      transform: translateX(0);
      opacity: 1;
    }
  }

  .drawer-hero {
    display: flex;
    align-items: flex-start;
    gap: 1rem;
  }

  .drawer-cover {
    width: 92px;
    height: 92px;
    border-radius: 12px;
    overflow: hidden;
    flex-shrink: 0;
    border: 1px solid var(--border-subtle);
    box-shadow: var(--shadow-sm);
  }

  .drawer-cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .drawer-cover.cover-fallback {
    display: flex;
    align-items: center;
    justify-content: center;
    position: relative;
  }

  .mini-vinyl {
    width: 62%;
    height: 62%;
    border-radius: 50%;
    background:
      radial-gradient(circle, #c9a06a 0 14%, #1b1712 15% 24%, rgba(255, 255, 255, 0.08) 25% 27%, #14110d 28% 100%);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.45);
    opacity: 0.9;
  }

  .cover-status {
    margin: -0.45rem 0 0;
    font-size: 0.74rem;
    color: var(--text-secondary);
  }

  .drawer-info {
    flex: 1;
    min-width: 0;
  }

  .drawer-info h3 {
    margin: 0.05rem 0 0.4rem;
    font-family: var(--font-display);
    font-size: 1.32rem;
    font-weight: 600;
    line-height: 1.18;
    letter-spacing: 0.01em;
  }

  .drawer-sub {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.8rem;
    color: var(--text-secondary);
  }

  .drawer-label {
    margin-top: 0.35rem;
    font-size: 0.76rem;
    color: var(--text-muted);
  }

  .close-btn {
    width: 30px;
    height: 30px;
    padding: 0;
    border-radius: 999px;
    background: transparent;
    border: 0;
    color: var(--text-secondary);
    flex-shrink: 0;
  }

  .close-btn:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .drawer-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.55rem;
  }

  .tracklist {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    margin-top: 0.25rem;
    padding-top: 0.75rem;
    border-top: 1px solid var(--border-subtle);
  }

  .track-row {
    background: transparent;
    border: 0;
    color: var(--text-primary);
    display: grid;
    grid-template-columns: 34px 1fr auto;
    align-items: center;
    gap: 0.55rem;
    text-align: left;
    justify-content: stretch;
    width: 100%;
    padding: 0.52rem 0.55rem;
    border-radius: var(--radius-sm);
    font-size: 0.85rem;
    font-weight: 500;
    transition: background 0.14s ease;
  }

  .track-row:hover:not(:disabled) {
    background: var(--bg-elevated);
  }

  .num,
  .dur {
    color: var(--text-muted);
    font-size: 0.74rem;
  }

  .track-row:hover .num {
    color: var(--accent);
  }

  .tr-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
