<script lang="ts">
  import { onMount } from "svelte";
  import {
    createPlaylist,
    deletePlaylist,
    getLibraryDashboard,
    getPlaylist,
    listFacets,
    listPlaylists,
    playTracks,
    removeTrackFromPlaylist,
  } from "./api";
  import { confirmDialog } from "./confirm";
  import Icon from "./Icon.svelte";
  import PersonalDashboard from "./personal/PersonalDashboard.svelte";
  import type {
    LibraryDashboard,
    LibraryFacets,
    Playlist,
    PlaylistWithTracks,
    SortDirection,
    TrackQuery,
    TrackSortField,
  } from "./types";

  let dashboard = $state<LibraryDashboard | null>(null);
  let playlists = $state<Playlist[]>([]);
  let facets = $state<LibraryFacets>({ genres: [], years: [], formats: [] });
  let loading = $state(true);
  let error = $state("");
  let message = $state("");

  let selected = $state<PlaylistWithTracks | null>(null);
  let selectedId = $state<string | null>(null);
  let busy = $state(false);

  let newName = $state("");
  let newDescription = $state("");
  let newKind = $state<"static" | "smart">("static");
  let smartGenre = $state("");
  let smartArtist = $state("");
  let smartYearMin = $state("");
  let smartYearMax = $state("");
  let smartFormat = $state("");
  let smartLossless = $state(false);
  let smartFavorites = $state(false);
  let smartMinRating = $state("");
  let smartSort = $state<TrackSortField>("title");
  let smartDir = $state<SortDirection>("asc");
  let smartLimit = $state("100");

  function parseIntOrNull(raw: string): number | null {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    const value = Number(trimmed);
    return Number.isFinite(value) ? Math.trunc(value) : null;
  }

  async function loadAll() {
    loading = true;
    error = "";
    try {
      const [dash, lists, facetData] = await Promise.all([
        getLibraryDashboard(),
        listPlaylists(),
        listFacets().catch(() => ({ genres: [], years: [], formats: [] })),
      ]);
      dashboard = dash;
      playlists = lists;
      facets = facetData;
      if (selectedId) {
        if (!lists.some((playlist) => playlist.id === selectedId)) {
          selected = null;
          selectedId = null;
        } else {
          selected = await getPlaylist(selectedId);
        }
      }
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    void loadAll();
  });

  async function openPlaylist(id: string) {
    error = "";
    try {
      selected = await getPlaylist(id);
      selectedId = id;
    } catch (e) {
      error = String(e);
    }
  }

  async function handleCreate() {
    error = "";
    message = "";
    if (!newName.trim()) {
      error = "Indica un nombre para la lista.";
      return;
    }
    busy = true;
    try {
      const filter: TrackQuery | null =
        newKind === "smart"
          ? {
              genre: smartGenre || null,
              artist: smartArtist.trim() || null,
              year_min: parseIntOrNull(smartYearMin),
              year_max: parseIntOrNull(smartYearMax),
              format: smartFormat || null,
              lossless: smartLossless ? true : null,
              search: null,
              favorites_only: smartFavorites,
              min_rating: parseIntOrNull(smartMinRating),
              sort: smartSort,
              direction: smartDir,
              limit: parseIntOrNull(smartLimit) ?? 100,
              offset: 0,
            }
          : null;
      const created = await createPlaylist({
        name: newName.trim(),
        description: newDescription.trim() || null,
        kind: newKind,
        filter,
      });
      message = `Lista "${created.name}" creada.`;
      newName = "";
      newDescription = "";
      playlists = await listPlaylists();
      await openPlaylist(created.id);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function handlePlayPlaylist() {
    if (!selected || selected.items.length === 0) return;
    try {
      await playTracks(
        selected.items.map((item) => item.id),
        0,
      );
      message = `Reproduciendo "${selected.playlist.name}".`;
    } catch (e) {
      error = String(e);
    }
  }

  async function handlePlayFrom(index: number) {
    if (!selected) return;
    try {
      await playTracks(
        selected.items.map((item) => item.id),
        index,
      );
    } catch (e) {
      error = String(e);
    }
  }

  async function handleDelete(playlist: Playlist) {
    const confirmed = await confirmDialog({
      title: "Eliminar lista de reproducción",
      message: `¿Eliminar la lista "${playlist.name}"?`,
      details: ["Se eliminará la lista y su orden de pistas; los archivos de audio no se tocan."],
      confirmLabel: "Eliminar lista",
      danger: true,
    });
    if (!confirmed) return;
    error = "";
    message = "";
    try {
      await deletePlaylist(playlist.id);
      if (selectedId === playlist.id) {
        selected = null;
        selectedId = null;
      }
      message = `Lista "${playlist.name}" eliminada.`;
      playlists = await listPlaylists();
    } catch (e) {
      error = String(e);
    }
  }

  async function handleRemoveTrack(trackId: string) {
    if (!selected) return;
    try {
      selected = await removeTrackFromPlaylist(selected.playlist.id, trackId);
      playlists = await listPlaylists();
    } catch (e) {
      error = String(e);
    }
  }

  function fmtDur(ms: number): string {
    const s = Math.floor(ms / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }

</script>

<div class="personal-view">
  <header class="view-head">
    <div>
      <p class="eyebrow">Personal</p>
      <h2 class="view-title">Mi biblioteca</h2>
      <p class="view-sub">Panel de escucha, listas y estadísticas de tu colección</p>
    </div>
    <div class="header-actions">
      <button type="button" class="secondary" onclick={() => void loadAll()} disabled={loading}>
        <Icon name="refresh" size={14} />
        {loading ? "Cargando…" : "Actualizar"}
      </button>
    </div>
  </header>

  {#if error}<div class="notice error">{error}</div>{/if}
  {#if message}<div class="notice ok">{message}</div>{/if}

  {#if dashboard}
    <PersonalDashboard {dashboard} />
  {/if}

  <section class="panel">
    <header class="panel-head">
      <h3>Listas de reproducción</h3>
      <p>Crea listas estáticas o inteligentes basadas en filtros dinámicos.</p>
    </header>

    <div class="playlist-create">
      <div class="create-row">
        <input
          type="text"
          bind:value={newName}
          placeholder="Nombre de la lista"
          aria-label="Nombre de la lista"
        />
        <input
          type="text"
          bind:value={newDescription}
          placeholder="Descripción (opcional)"
          aria-label="Descripción de la lista"
        />
        <select bind:value={newKind} aria-label="Tipo de lista">
          <option value="static">Estática</option>
          <option value="smart">Inteligente</option>
        </select>
        <button type="button" onclick={() => void handleCreate()} disabled={busy}>
          <Icon name="check" size={13} /> Crear lista
        </button>
      </div>
      {#if newKind === "smart"}
        <div class="smart-filter">
          <label>
            Género
            <select bind:value={smartGenre}>
              <option value="">Cualquiera</option>
              {#each facets.genres as genre (genre.name)}
                <option value={genre.name}>{genre.name}</option>
              {/each}
            </select>
          </label>
          <label>
            Artista
            <input type="text" bind:value={smartArtist} placeholder="Cualquiera" />
          </label>
          <label>
            Año mín.
            <input type="number" bind:value={smartYearMin} placeholder="—" />
          </label>
          <label>
            Año máx.
            <input type="number" bind:value={smartYearMax} placeholder="—" />
          </label>
          <label>
            Formato
            <select bind:value={smartFormat}>
              <option value="">Cualquiera</option>
              {#each facets.formats as fmt (`${fmt.format}-${fmt.is_lossless}`)}
                <option value={fmt.format}>{fmt.format}</option>
              {/each}
            </select>
          </label>
          <label>
            Valoración mín.
            <select bind:value={smartMinRating}>
              <option value="">Cualquiera</option>
              <option value="1">★ 1+</option>
              <option value="2">★ 2+</option>
              <option value="3">★ 3+</option>
              <option value="4">★ 4+</option>
              <option value="5">★ 5</option>
            </select>
          </label>
          <label>
            Orden
            <select bind:value={smartSort}>
              <option value="title">Título</option>
              <option value="artist">Artista</option>
              <option value="album">Álbum</option>
              <option value="year">Año</option>
              <option value="added_at">Añadidos</option>
              <option value="duration">Duración</option>
              <option value="play_count">Reproducciones</option>
            </select>
          </label>
          <label>
            Dirección
            <select bind:value={smartDir}>
              <option value="asc">Ascendente</option>
              <option value="desc">Descendente</option>
            </select>
          </label>
          <label>
            Límite
            <input type="number" min="1" max="500" bind:value={smartLimit} />
          </label>
          <label class="check-label">
            <input type="checkbox" bind:checked={smartLossless} /> Solo lossless
          </label>
          <label class="check-label">
            <input type="checkbox" bind:checked={smartFavorites} /> Solo favoritos
          </label>
        </div>
      {/if}
    </div>

    <div class="playlists-grid">
      <div class="playlist-list">
        {#if playlists.length === 0}
          <p class="muted">No hay listas todavía. Crea la primera arriba.</p>
        {:else}
          {#each playlists as playlist (playlist.id)}
            <div class="playlist-row" class:active={selectedId === playlist.id}>
              <button
                type="button"
                class="playlist-open"
                onclick={() => void openPlaylist(playlist.id)}
              >
                <span class="playlist-name">{playlist.name}</span>
                <span class="playlist-meta">
                  <span class="badge" class:smart={playlist.kind === "smart"}>
                    {playlist.kind === "smart" ? "Inteligente" : "Estática"}
                  </span>
                  <span class="mono">
                    {playlist.track_count} pista{playlist.track_count === 1 ? "" : "s"}
                  </span>
                </span>
              </button>
              <button
                type="button"
                class="secondary sm icon-only"
                title="Eliminar lista"
                aria-label={`Eliminar ${playlist.name}`}
                onclick={() => void handleDelete(playlist)}
              >
                <Icon name="x" size={12} />
              </button>
            </div>
          {/each}
        {/if}
      </div>

      <div class="playlist-detail">
        {#if !selected}
          <p class="muted">Selecciona una lista para ver sus pistas.</p>
        {:else}
          <header class="detail-head">
            <div>
              <h4>{selected.playlist.name}</h4>
              {#if selected.playlist.description}
                <p class="muted">{selected.playlist.description}</p>
              {/if}
              <p class="detail-meta">
                <span class="badge" class:smart={selected.playlist.kind === "smart"}>
                  {selected.playlist.kind === "smart" ? "Inteligente" : "Estática"}
                </span>
                <span>{selected.total} pista{selected.total === 1 ? "" : "s"}</span>
              </p>
            </div>
            <div class="detail-actions">
              <button
                type="button"
                onclick={() => void handlePlayPlaylist()}
                disabled={selected.items.length === 0}
              >
                <Icon name="play" size={13} filled /> Reproducir
              </button>
            </div>
          </header>
          {#if selected.playlist.kind === "static"}
            <p class="muted small">
              Para añadir pistas, selecciónalas en la Biblioteca y usa «Añadir a lista».
            </p>
          {/if}
          {#if selected.items.length === 0}
            <p class="muted">Esta lista no tiene pistas.</p>
          {:else}
            <div class="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th>#</th>
                    <th>Pista</th>
                    <th>Artista</th>
                    <th>Álbum</th>
                    <th>Dur.</th>
                    <th></th>
                  </tr>
                </thead>
                <tbody>
                  {#each selected.items as item, idx (item.id)}
                    <tr>
                      <td class="mono">{idx + 1}</td>
                      <td class="cell-strong">{item.title}</td>
                      <td>{item.artist}</td>
                      <td>{item.album_title}</td>
                      <td class="mono">{fmtDur(item.duration_ms)}</td>
                      <td class="row-actions">
                        <button
                          type="button"
                          class="secondary sm icon-only"
                          title="Reproducir desde aquí"
                          aria-label={`Reproducir ${item.title}`}
                          onclick={() => void handlePlayFrom(idx)}
                        >
                          <Icon name="play" size={12} filled />
                        </button>
                        {#if selected.playlist.kind === "static"}
                          <button
                            type="button"
                            class="secondary sm icon-only"
                            title="Quitar de la lista"
                            aria-label={`Quitar ${item.title}`}
                            onclick={() => void handleRemoveTrack(item.id)}
                          >
                            <Icon name="x" size={12} />
                          </button>
                        {/if}
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}
        {/if}
      </div>
    </div>
  </section>
</div>

<style>
  .personal-view {
    display: flex;
    flex-direction: column;
    gap: 1.1rem;
  }

  .header-actions {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .notice {
    padding: 0.6rem 0.8rem;
    border-radius: var(--radius-md);
    font-size: 0.8rem;
    border: 1px solid var(--border-subtle);
  }

  .notice.error {
    background: var(--danger-soft);
    color: var(--danger);
    border-color: rgba(217, 139, 122, 0.32);
  }

  .notice.ok {
    background: var(--ok-soft);
    color: var(--ok);
    border-color: rgba(147, 184, 157, 0.3);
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

  .playlist-create {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }

  .create-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }

  .create-row input {
    flex: 1;
    min-width: 170px;
    font-size: 0.8rem;
  }

  .create-row select {
    font-size: 0.78rem;
    min-width: 130px;
  }

  .smart-filter {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 0.55rem 0.7rem;
    padding: 0.75rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
  }

  .smart-filter label {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    font-size: 0.66rem;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .smart-filter input,
  .smart-filter select {
    font-size: 0.76rem;
    letter-spacing: normal;
    text-transform: none;
    color: var(--text-primary);
  }

  .smart-filter .check-label {
    flex-direction: row;
    align-items: center;
    gap: 0.4rem;
    text-transform: none;
    letter-spacing: normal;
    font-size: 0.76rem;
    color: var(--text-secondary);
  }

  .playlists-grid {
    display: grid;
    grid-template-columns: minmax(210px, 300px) 1fr;
    gap: 0.85rem;
    align-items: start;
  }

  .playlist-list {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .playlist-row {
    display: flex;
    align-items: center;
    gap: 0.35rem;
    padding: 0.35rem;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    background: var(--bg-inset);
  }

  .playlist-row.active {
    border-color: rgba(201, 160, 106, 0.45);
    background: var(--accent-soft);
  }

  .playlist-open {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.2rem;
    background: transparent;
    border: 0;
    padding: 0.25rem 0.35rem;
    text-align: left;
    color: var(--text-primary);
  }

  .playlist-open:hover:not(:disabled) {
    background: transparent;
    color: var(--text-primary);
  }

  .playlist-name {
    font-size: 0.83rem;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
  }

  .playlist-meta {
    display: flex;
    gap: 0.4rem;
    align-items: center;
    font-size: 0.68rem;
    color: var(--text-muted);
  }

  .playlist-detail {
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    background: var(--bg-inset);
    padding: 0.85rem;
    min-height: 180px;
    min-width: 0;
  }

  .detail-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.6rem;
    margin-bottom: 0.4rem;
  }

  .detail-head h4 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1rem;
    font-weight: 600;
  }

  .detail-meta {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    margin: 0.3rem 0 0;
    font-size: 0.72rem;
    color: var(--text-muted);
  }

  .detail-actions {
    display: flex;
    gap: 0.4rem;
    flex-shrink: 0;
  }

  .badge.smart {
    color: var(--accent);
    border-color: rgba(201, 160, 106, 0.4);
    background: var(--accent-soft);
  }

  .muted {
    margin: 0;
    color: var(--text-muted);
    font-size: 0.78rem;
  }

  .muted.small {
    font-size: 0.7rem;
    margin: 0.2rem 0 0.55rem;
  }

  .table-wrap {
    overflow: auto;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-surface);
  }

  table {
    width: 100%;
    min-width: 620px;
    border-collapse: collapse;
    font-size: 0.78rem;
  }

  th,
  td {
    text-align: left;
    padding: 0.45rem 0.6rem;
    border-bottom: 1px solid var(--border-subtle);
  }

  thead th {
    font-size: 0.62rem;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: var(--text-muted);
    background: rgba(36, 32, 26, 0.92);
  }

  tbody tr:last-child td {
    border-bottom: 0;
  }

  .cell-strong {
    font-weight: 600;
    color: var(--text-primary);
  }

  .row-actions {
    display: flex;
    gap: 0.3rem;
    justify-content: flex-end;
  }

  .sm {
    padding: 0.28rem 0.5rem;
    font-size: 0.7rem;
  }

  .icon-only {
    padding: 0.28rem 0.4rem;
  }

  @media (max-width: 900px) {
    .playlists-grid {
      grid-template-columns: 1fr;
    }
  }
</style>

