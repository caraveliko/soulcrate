<script lang="ts">
  import { getAlbumCoverUrl } from "../api";
  import type { LibraryDashboard } from "../types";

  interface Props {
    dashboard: LibraryDashboard;
  }

  let { dashboard }: Props = $props();

  function fmtHours(ms: number): string {
    const totalMinutes = Math.floor(ms / 60000);
    const hours = Math.floor(totalMinutes / 60);
    const minutes = totalMinutes % 60;
    if (hours === 0) return `${minutes} min`;
    return `${hours} h ${minutes} min`;
  }

  const losslessRatio = $derived.by(() => {
    if (dashboard.total_albums === 0) return "—";
    return `${Math.round((dashboard.lossless_albums / dashboard.total_albums) * 100)}%`;
  });

  const maxDecade = $derived(
    Math.max(1, ...dashboard.decades.map((decade) => decade.albums)),
  );
</script>

<section class="summary-grid" aria-label="Resumen de la biblioteca">
  <div class="stat-card">
    <span class="stat-label">Álbumes</span>
    <strong class="stat-value">{dashboard.total_albums}</strong>
    <span class="stat-hint">
      {dashboard.total_tracks} pistas · {fmtHours(dashboard.total_duration_ms)}
    </span>
  </div>
  <div class="stat-card">
    <span class="stat-label">Ratio lossless</span>
    <strong class="stat-value">{losslessRatio}</strong>
    <span class="stat-hint">
      {dashboard.lossless_albums} lossless · {dashboard.lossy_albums} lossy
    </span>
  </div>
  <div class="stat-card">
    <span class="stat-label">Reproducciones</span>
    <strong class="stat-value">{dashboard.total_plays}</strong>
    <span class="stat-hint">historial acumulado</span>
  </div>
  <div class="stat-card">
    <span class="stat-label">Añadidos (30 días)</span>
    <strong class="stat-value">{dashboard.added_last_30_days}</strong>
    <span class="stat-hint">nuevos álbumes</span>
  </div>
</section>

<div class="two-col">
  <section class="panel">
    <header class="panel-head">
      <h3>Añadidos recientemente</h3>
      <p>Los últimos álbumes indexados en la biblioteca.</p>
    </header>
    {#if dashboard.recently_added.length === 0}
      <p class="muted">Aún no hay álbumes en la biblioteca.</p>
    {:else}
      <ul class="mini-list">
        {#each dashboard.recently_added as album (album.id)}
          <li class="mini-row">
            <span class="mini-cover">
              <img src={getAlbumCoverUrl(album.id, 200)} alt={album.title} loading="lazy" />
            </span>
            <span class="mini-meta">
              <strong title={album.title}>{album.title}</strong>
              <span>{album.album_artist} · {album.year ?? "—"}</span>
            </span>
            <span class="badge" class:lossless={album.is_lossless}>{album.format}</span>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section class="panel">
    <header class="panel-head">
      <h3>Más escuchados</h3>
      <p>Pistas ordenadas por número de reproducciones.</p>
    </header>
    {#if dashboard.top_played.length === 0}
      <p class="muted">Todavía no hay reproducciones registradas.</p>
    {:else}
      <ol class="top-list">
        {#each dashboard.top_played as entry, idx (entry.track_id)}
          <li class="top-row">
            <span class="rank mono">{idx + 1}</span>
            <span class="mini-meta">
              <strong title={entry.title}>{entry.title}</strong>
              <span>{entry.artist} · {entry.album_title}</span>
            </span>
            <span class="plays mono">{entry.play_count}×</span>
          </li>
        {/each}
      </ol>
    {/if}
  </section>
</div>

<section class="panel">
  <header class="panel-head">
    <h3>Décadas</h3>
    <p>Distribución de álbumes por década de publicación.</p>
  </header>
  {#if dashboard.decades.length === 0}
    <p class="muted">No hay años registrados todavía.</p>
  {:else}
    <div class="decade-list">
      {#each dashboard.decades as decade (decade.decade)}
        <div class="decade-row">
          <span class="mono decade-label">{decade.decade}s</span>
          <span class="decade-bar-track">
            <span
              class="decade-bar"
              style={`width: ${Math.max(4, Math.round((decade.albums / maxDecade) * 100))}%`}
            ></span>
          </span>
          <span class="mono decade-count">{decade.albums}</span>
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .summary-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(165px, 1fr));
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

  .stat-hint {
    font-size: 0.72rem;
    color: var(--text-secondary);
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

  .two-col {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(320px, 1fr));
    gap: 0.9rem;
  }

  .mini-list,
  .top-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .mini-row,
  .top-row {
    display: flex;
    align-items: center;
    gap: 0.65rem;
    min-width: 0;
  }

  .mini-cover {
    width: 40px;
    height: 40px;
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg-inset);
    flex-shrink: 0;
  }

  .mini-cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .mini-meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
    gap: 0.12rem;
  }

  .mini-meta strong {
    font-size: 0.82rem;
    font-weight: 600;
    color: var(--text-primary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .mini-meta span {
    font-size: 0.72rem;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .rank {
    width: 20px;
    font-size: 0.72rem;
    color: var(--text-muted);
    text-align: right;
    flex-shrink: 0;
  }

  .plays {
    font-size: 0.76rem;
    color: var(--accent);
    flex-shrink: 0;
  }

  .decade-list {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .decade-row {
    display: grid;
    grid-template-columns: 52px 1fr 34px;
    align-items: center;
    gap: 0.6rem;
  }

  .decade-label {
    font-size: 0.74rem;
    color: var(--text-secondary);
  }

  .decade-bar-track {
    height: 12px;
    border-radius: 999px;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    overflow: hidden;
  }

  .decade-bar {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: linear-gradient(90deg, rgba(201, 160, 106, 0.55), var(--accent));
  }

  .decade-count {
    font-size: 0.74rem;
    color: var(--text-secondary);
    text-align: right;
  }

  .muted {
    margin: 0;
    color: var(--text-secondary);
    font-size: 0.8rem;
  }
</style>
