<script lang="ts">
  import type { LibraryHealthReport } from "../types";

  interface Props {
    report: LibraryHealthReport;
  }

  let { report }: Props = $props();

  function issueLabel(code: string): string {
    const labels: Record<string, string> = {
      missing_year: "Sin año",
      missing_genre: "Sin género",
      missing_cover: "Sin carátula",
      missing_discogs: "Sin Discogs",
    };
    return labels[code] ?? code;
  }
</script>

<section class="panel">
  <header class="panel-head">
    <h3>Pistas faltantes</h3>
    <p>Archivos que desaparecieron del disco ({report.total_missing_tracks}).</p>
  </header>
  {#if report.missing_tracks.length === 0}
    <div class="hint">No hay pistas ausentes.</div>
  {:else}
    <ul class="issue-list">
      {#each report.missing_tracks as issue (issue.track_id)}
        <li>
          <strong>{issue.artist}</strong> — {issue.title}
          <span class="muted">· {issue.album_title}</span>
          <div class="path">{issue.file_path}</div>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<section class="panel">
  <header class="panel-head">
    <h3>Duplicados</h3>
    <p>Grupos con la misma clave normalizada artista/álbum.</p>
  </header>
  {#if report.duplicate_albums.length === 0}
    <div class="hint">Sin duplicados detectados.</div>
  {:else}
    {#each report.duplicate_albums as group (group.normalized_key)}
      <div class="dup-group">
        <div class="dup-key">{group.normalized_key}</div>
        <ul class="album-ref-list">
          {#each group.albums as album (album.id)}
            <li>
              <strong>{album.album_artist}</strong> — {album.title}
              ({album.year ?? "—"})
              <span class="badge" class:lossless={album.is_lossless}>{album.format}</span>
              <div class="path">{album.root_path}</div>
            </li>
          {/each}
        </ul>
      </div>
    {/each}
  {/if}
</section>

<section class="panel">
  <header class="panel-head">
    <h3>Lossy reemplazables por lossless</h3>
    <p>Mismo álbum en pérdida y sin pérdida; puedes retirar la copia lossy manualmente.</p>
  </header>
  {#if report.lossy_upgrades.length === 0}
    <div class="hint">No hay copias lossy reemplazables.</div>
  {:else}
    {#each report.lossy_upgrades as group (group.key)}
      <div class="dup-group">
        <div class="dup-key">{group.key}</div>
        <div class="upgrade-cols">
          <div>
            <span class="col-label lossless">Lossless</span>
            <ul class="album-ref-list">
              {#each group.lossless as album (album.id)}
                <li>
                  {album.title}
                  <span class="badge lossless">{album.format}</span>
                  <div class="path">{album.root_path}</div>
                </li>
              {/each}
            </ul>
          </div>
          <div>
            <span class="col-label lossy">Lossy</span>
            <ul class="album-ref-list">
              {#each group.lossy as album (album.id)}
                <li>
                  {album.title}
                  <span class="badge">{album.format}</span>
                  <div class="path">{album.root_path}</div>
                </li>
              {/each}
            </ul>
          </div>
        </div>
      </div>
    {/each}
  {/if}
</section>

<section class="panel">
  <header class="panel-head">
    <h3>Álbumes incompletos</h3>
    <p>Año, género, carátula o ID de Discogs ausentes.</p>
  </header>
  {#if report.incomplete_albums.length === 0}
    <div class="hint">Todos los álbumes están completos.</div>
  {:else}
    <ul class="issue-list">
      {#each report.incomplete_albums as entry (entry.album.id)}
        <li>
          <strong>{entry.album.album_artist}</strong> — {entry.album.title}
          ({entry.album.year ?? "—"})
          <span class="issue-badges">
            {#each entry.issues as issue (issue)}
              <span class="badge warn">{issueLabel(issue)}</span>
            {/each}
          </span>
          <div class="path">{entry.album.root_path}</div>
        </li>
      {/each}
    </ul>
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

  .path {
    font-family: var(--font-mono);
    font-size: 0.7rem;
    color: var(--text-muted);
    word-break: break-all;
    margin-top: 0.15rem;
  }

  .badge.warn {
    background: var(--warn-soft);
    color: var(--warn);
    border-color: rgba(217, 169, 98, 0.35);
  }

  .hint {
    font-size: 0.8rem;
    color: var(--text-secondary);
  }

  .muted {
    color: var(--text-muted);
    font-size: 0.78rem;
  }

  .issue-list,
  .album-ref-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .issue-list > li {
    padding: 0.5rem 0.6rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-size: 0.8rem;
  }

  .issue-badges {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 0.3rem;
    margin-left: 0.4rem;
  }

  .dup-group {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    padding: 0.55rem 0.6rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }

  .dup-key {
    font-family: var(--font-mono);
    font-size: 0.72rem;
    color: var(--accent);
  }

  .album-ref-list li {
    font-size: 0.79rem;
  }

  .upgrade-cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 0.75rem;
  }

  .col-label {
    display: inline-block;
    font-size: 0.6rem;
    font-weight: 700;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    margin-bottom: 0.25rem;
    color: var(--text-muted);
  }

  .col-label.lossless {
    color: var(--ok);
  }

  .col-label.lossy {
    color: var(--warn);
  }
</style>
