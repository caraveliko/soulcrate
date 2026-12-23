<script lang="ts">
  import { getAlbum, listAlbumsPage, listArtistsPage } from "../api";
  import CoverArt from "../components/CoverArt.svelte";
  import Icon from "../Icon.svelte";
  import type { Album, AlbumWithTracks, ArtistSummary, FacetCount } from "../types";

  interface Props {
    genres: FacetCount[];
    searchQuery: string;
    selectedGenre: string | null;
    onSelectGenre: (genre: string | null) => void;
    onSelectAlbum: (albumId: string) => void | Promise<void>;
    onPlayAlbum: (albumId: string, startIndex: number) => void | Promise<void>;
  }

  let {
    genres,
    searchQuery,
    selectedGenre,
    onSelectGenre,
    onSelectAlbum,
    onPlayAlbum,
  }: Props = $props();

  const ALBUM_PAGE_SIZE = 60;
  const ARTIST_PAGE_SIZE = 300;

  let browserOpen = $state(localStorage.getItem("sc.facetsOpen") !== "0");
  let selectedArtist = $state<string | null>(localStorage.getItem("sc.facetsArtist") || null);

  let genreFilter = $state("");
  let artistFilter = $state("");

  let artists = $state<ArtistSummary[]>([]);
  let artistsTotal = $state(0);
  let artistsLoading = $state(false);

  let albums = $state<Album[]>([]);
  let albumsTotal = $state(0);
  let albumsLoading = $state(false);

  let details = $state<Record<string, AlbumWithTracks>>({});
  let inflightDetails = new Set<string>();
  let sentinel = $state<HTMLDivElement | undefined>(undefined);

  let artistReqSeq = 0;
  let albumReqSeq = 0;

  const filteredGenres = $derived(
    genreFilter.trim()
      ? genres.filter((g) => g.name.toLowerCase().includes(genreFilter.trim().toLowerCase()))
      : genres,
  );

  const totalAlbumsAcrossGenres = $derived(genres.reduce((acc, g) => acc + g.count, 0));

  function toggleBrowser() {
    browserOpen = !browserOpen;
    localStorage.setItem("sc.facetsOpen", browserOpen ? "1" : "0");
  }

  function selectGenre(genre: string | null) {
    onSelectGenre(genre);
    selectedArtist = null;
    localStorage.removeItem("sc.facetsArtist");
  }

  function selectArtist(artist: string | null) {
    selectedArtist = artist;
    if (artist) localStorage.setItem("sc.facetsArtist", artist);
    else localStorage.removeItem("sc.facetsArtist");
  }

  async function loadArtists() {
    const seq = ++artistReqSeq;
    artistsLoading = true;
    try {
      const page = await listArtistsPage({
        genre: selectedGenre,
        search: artistFilter.trim() || searchQuery.trim() || null,
        sort: "name",
        direction: "asc",
        limit: ARTIST_PAGE_SIZE,
        offset: 0,
      });
      if (seq !== artistReqSeq) return;
      artists = page.items;
      artistsTotal = page.total;
    } catch (e) {
      if (seq === artistReqSeq) console.error("facets listArtistsPage failed", e);
    } finally {
      if (seq === artistReqSeq) artistsLoading = false;
    }
  }

  async function loadAlbums(reset: boolean) {
    const seq = ++albumReqSeq;
    const offset = reset ? 0 : albums.length;
    albumsLoading = true;
    try {
      const page = await listAlbumsPage({
        genre: selectedGenre,
        artist: selectedArtist,
        sort: selectedArtist ? "year" : "artist",
        direction: "asc",
        limit: ALBUM_PAGE_SIZE,
        offset,
      });
      if (seq !== albumReqSeq) return;
      albums = reset ? page.items : [...albums, ...page.items];
      albumsTotal = page.total;
    } catch (e) {
      if (seq === albumReqSeq) console.error("facets listAlbumsPage failed", e);
    } finally {
      if (seq === albumReqSeq) albumsLoading = false;
    }
  }

  $effect(() => {
    const g = selectedGenre;
    const af = artistFilter.trim();
    const sq = searchQuery.trim();
    void g;
    const timer = setTimeout(() => void loadArtists(), af || sq ? 180 : 0);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const g = selectedGenre;
    const a = selectedArtist;
    void g;
    void a;
    void loadAlbums(true);
  });

  function fmtDur(ms: number): string {
    const s = Math.floor(Math.max(0, ms) / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }

  async function ensureDetails(albumId: string) {
    if (details[albumId] || inflightDetails.has(albumId)) return;
    inflightDetails.add(albumId);
    try {
      const full = await getAlbum(albumId);
      details = { ...details, [albumId]: full };
    } catch {
      // Ignore transient per-album errors
    } finally {
      inflightDetails.delete(albumId);
    }
  }

  function observeAlbum(node: HTMLElement, albumId: string) {
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          void ensureDetails(albumId);
          obs.disconnect();
        }
      },
      { rootMargin: "350px" },
    );
    obs.observe(node);
    return {
      destroy() {
        obs.disconnect();
      },
    };
  }

  $effect(() => {
    const el = sentinel;
    if (!el) return;
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting) && !albumsLoading && albums.length < albumsTotal) {
          void loadAlbums(false);
        }
      },
      { rootMargin: "500px" },
    );
    obs.observe(el);
    return () => obs.disconnect();
  });
</script>

<div class="grouped-shell">
  <div class="facets-breadcrumb">
    <nav class="crumb-trail" aria-label="Jerarquía de agrupación">
      <button
        type="button"
        class="crumb"
        class:active={!selectedGenre && !selectedArtist}
        onclick={() => selectGenre(null)}
      >
        Todos los géneros
      </button>
      {#if selectedGenre}
        <span class="crumb-sep">/</span>
        <button
          type="button"
          class="crumb"
          class:active={!selectedArtist}
          onclick={() => selectArtist(null)}
        >
          {selectedGenre}
        </button>
      {/if}
      {#if selectedArtist}
        <span class="crumb-sep">/</span>
        <span class="crumb active">{selectedArtist}</span>
      {/if}
      <span class="crumb-count mono">
        {albumsTotal} álbum{albumsTotal === 1 ? "" : "es"}
      </span>
    </nav>

    <button
      type="button"
      class="secondary sm facets-toggle"
      onclick={toggleBrowser}
    >
      <Icon name={browserOpen ? "chevron-down" : "chevron-right"} size={13} />
      {browserOpen ? "Ocultar columnas" : "Género / Artista"}
    </button>
  </div>

  {#if browserOpen}
    <div class="facets-columns">
      <div class="facet-col">
        <div class="facet-head">
          <span class="facet-title">Género</span>
          <input
            type="search"
            class="facet-search"
            bind:value={genreFilter}
            placeholder="Filtrar…"
            aria-label="Filtrar géneros"
          />
        </div>
        <div class="facet-list" role="listbox" aria-label="Géneros">
          <button
            type="button"
            class="facet-item"
            class:active={!selectedGenre}
            onclick={() => selectGenre(null)}
          >
            <span class="fi-name">Todos</span>
            <span class="fi-cnt mono">{totalAlbumsAcrossGenres}</span>
          </button>
          {#each filteredGenres as g (g.name)}
            <button
              type="button"
              class="facet-item"
              class:active={selectedGenre === g.name}
              onclick={() => selectGenre(g.name)}
            >
              <span class="fi-name">{g.name}</span>
              <span class="fi-cnt mono">{g.count}</span>
            </button>
          {/each}
        </div>
      </div>

      <div class="facet-col">
        <div class="facet-head">
          <span class="facet-title">Artista</span>
          <input
            type="search"
            class="facet-search"
            bind:value={artistFilter}
            placeholder="Filtrar…"
            aria-label="Filtrar artistas"
          />
        </div>
        <div class="facet-list" role="listbox" aria-label="Artistas">
          <button
            type="button"
            class="facet-item"
            class:active={!selectedArtist}
            onclick={() => selectArtist(null)}
          >
            <span class="fi-name">Todos los artistas</span>
            <span class="fi-cnt mono">{artistsTotal}</span>
          </button>
          {#if artistsLoading && artists.length === 0}
            <div class="facet-empty">Cargando…</div>
          {:else}
            {#each artists as a (a.name)}
              <button
                type="button"
                class="facet-item"
                class:active={selectedArtist === a.name}
                onclick={() => selectArtist(a.name)}
              >
                <span class="fi-name">{a.name}</span>
                <span class="fi-cnt mono">{a.album_count}</span>
              </button>
            {:else}
              <div class="facet-empty">Sin artistas</div>
            {/each}
          {/if}
        </div>
      </div>
    </div>
  {/if}

  <div class="grouped-list">
    {#if albums.length === 0 && albumsLoading}
      <div class="load-sentinel">Cargando álbumes…</div>
    {:else if albums.length === 0}
      <div class="empty-state">
        <h3>Sin álbumes</h3>
        <p>Prueba a elegir otro género o artista.</p>
      </div>
    {:else}
      {#each albums as alb (alb.id)}
        {@const full = details[alb.id]}
        <section class="group-block" use:observeAlbum={alb.id}>
          <div class="group-head">
            <button
              type="button"
              class="group-title-btn"
              onclick={() => void onSelectAlbum(alb.id)}
              title="Ver detalles del álbum"
            >
              <span class="group-artist">{alb.album_artist}</span>
              <span class="group-sep">—</span>
              {#if alb.year}
                <span class="group-year mono">[{alb.year}]</span>
              {/if}
              <span class="group-album">{alb.title}</span>
            </button>
            <span class="group-meta mono">
              {alb.total_tracks} pista{alb.total_tracks === 1 ? "" : "s"} · {fmtDur(alb.total_duration_ms)}
            </span>
          </div>

          <div class="group-body">
            <div class="group-tracks">
              {#if full}
                {#each full.tracks as tr, idx (tr.id)}
                  <button
                    type="button"
                    class="g-track-row"
                    onclick={() => void onPlayAlbum(alb.id, idx)}
                  >
                    <span class="mono g-num">{String(tr.track_number).padStart(2, "0")}</span>
                    <span class="g-title">{tr.title}</span>
                    <span class="mono g-dur">{fmtDur(tr.duration_ms)}</span>
                  </button>
                {/each}
              {:else}
                <div class="g-loading">Cargando pistas…</div>
              {/if}
            </div>

            <button
              type="button"
              class="group-cover-btn"
              aria-label={`Reproducir ${alb.title}`}
              onclick={() => void onPlayAlbum(alb.id, 0)}
            >
              <CoverArt albumId={alb.id} alt={alb.title} size={400} />
              <span class="g-cover-play" aria-hidden="true">
                <Icon name="play" size={16} filled />
              </span>
            </button>
          </div>
        </section>
      {/each}

      {#if albums.length < albumsTotal}
        <div class="load-sentinel" bind:this={sentinel}>
          {albumsLoading ? "Cargando…" : `Mostrando ${albums.length} de ${albumsTotal}`}
        </div>
      {/if}
    {/if}
  </div>
</div>

<style>
  .grouped-shell {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
  }

  .facets-breadcrumb {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    flex-wrap: wrap;
    padding: 0.45rem 0.7rem;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: 9px;
  }

  .crumb-trail {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.35rem;
    font-size: 0.82rem;
  }

  .crumb {
    background: transparent;
    border: 0;
    padding: 0.12rem 0.25rem;
    border-radius: 5px;
    color: var(--text-secondary);
    font-size: 0.82rem;
    font-weight: 500;
  }

  button.crumb:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .crumb.active {
    color: var(--accent);
    font-weight: 600;
  }

  .crumb-sep {
    color: var(--text-muted);
    opacity: 0.6;
  }

  .crumb-count {
    margin-left: 0.45rem;
    font-size: 0.7rem;
    color: var(--text-muted);
  }

  .facets-toggle {
    padding: 0.28rem 0.6rem;
    font-size: 0.72rem;
    gap: 0.35rem;
  }

  .facets-columns {
    display: grid;
    grid-template-columns: 1fr 1.25fr;
    gap: 0.75rem;
  }

  .facet-col {
    display: flex;
    flex-direction: column;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: 10px;
    overflow: hidden;
    max-height: 224px;
  }

  .facet-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.45rem 0.6rem;
    background: var(--bg-inset);
    border-bottom: 1px solid var(--border-subtle);
  }

  .facet-title {
    font-size: 0.62rem;
    font-weight: 700;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .facet-search {
    width: 140px;
    padding: 0.2rem 0.5rem;
    font-size: 0.74rem;
    border-radius: 6px;
    background: var(--bg-surface);
  }

  .facet-list {
    display: flex;
    flex-direction: column;
    overflow-y: auto;
    padding: 0.25rem;
    gap: 1px;
  }

  .facet-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    width: 100%;
    padding: 0.34rem 0.55rem;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    font-size: 0.8rem;
    text-align: left;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .facet-item:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .facet-item.active {
    background: var(--accent-soft);
    color: var(--text-primary);
    font-weight: 600;
    box-shadow: inset 2px 0 0 var(--accent);
  }

  .fi-name {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .fi-cnt {
    font-size: 0.68rem;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .facet-empty {
    padding: 0.9rem;
    text-align: center;
    font-size: 0.76rem;
    color: var(--text-muted);
  }

  .grouped-list {
    display: flex;
    flex-direction: column;
    gap: 1.05rem;
  }

  .group-block {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 0.7rem 0.9rem 0.85rem;
    content-visibility: auto;
    contain-intrinsic-size: auto 240px;
  }

  .group-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 0.75rem;
    padding-bottom: 0.45rem;
    margin-bottom: 0.55rem;
    border-bottom: 1px solid rgba(201, 160, 106, 0.28);
  }

  .group-title-btn {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 0.35rem;
    background: transparent;
    border: 0;
    padding: 0;
    color: var(--accent);
    font-size: 0.9rem;
    font-weight: 600;
    text-align: left;
  }

  .group-title-btn:hover:not(:disabled) {
    background: transparent;
    color: var(--accent-hover);
  }

  .group-sep {
    opacity: 0.55;
  }

  .group-year {
    font-size: 0.8rem;
    opacity: 0.85;
  }

  .group-album {
    color: var(--text-primary);
    font-weight: 600;
  }

  .group-meta {
    font-size: 0.7rem;
    color: var(--text-muted);
    white-space: nowrap;
  }

  .group-body {
    display: grid;
    grid-template-columns: 1fr 180px;
    gap: 1rem;
    align-items: start;
  }

  .group-tracks {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }

  .g-track-row {
    display: grid;
    grid-template-columns: 32px 1fr auto;
    align-items: center;
    gap: 0.55rem;
    width: 100%;
    text-align: left;
    background: transparent;
    border: 0;
    border-radius: 5px;
    padding: 0.32rem 0.48rem;
    font-size: 0.82rem;
    color: var(--text-secondary);
    transition: background 0.12s ease, color 0.12s ease;
  }

  .g-track-row:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .g-num {
    font-size: 0.72rem;
    color: var(--text-muted);
  }

  .g-track-row:hover .g-num {
    color: var(--accent);
  }

  .g-title {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .g-dur {
    font-size: 0.72rem;
    color: var(--text-muted);
  }

  .g-loading {
    font-size: 0.78rem;
    color: var(--text-muted);
    padding: 0.5rem 0.4rem;
  }

  .group-cover-btn {
    position: relative;
    width: 180px;
    height: 180px;
    padding: 0;
    border: 0;
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg-elevated);
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.38);
  }

  .g-cover-play {
    position: absolute;
    right: 0.55rem;
    bottom: 0.55rem;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--accent);
    color: var(--accent-contrast);
    opacity: 0;
    transform: translateY(4px);
    transition: opacity 0.16s ease, transform 0.16s ease;
    box-shadow: 0 6px 16px rgba(0, 0, 0, 0.5);
  }

  .group-cover-btn:hover .g-cover-play {
    opacity: 1;
    transform: translateY(0);
  }

  .load-sentinel {
    padding: 0.9rem;
    text-align: center;
    color: var(--text-muted);
    font-size: 0.75rem;
  }

  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.35rem;
    padding: 3rem 1.5rem;
    border: 1px dashed var(--border-strong);
    border-radius: var(--radius-lg);
    text-align: center;
  }

  .empty-state h3 {
    margin: 0;
    font-family: var(--font-display);
  }

  .empty-state p {
    margin: 0;
    color: var(--text-secondary);
    font-size: 0.84rem;
  }

  @media (max-width: 820px) {
    .facets-columns {
      grid-template-columns: 1fr;
    }

    .group-body {
      grid-template-columns: 1fr 124px;
    }

    .group-cover-btn {
      width: 124px;
      height: 124px;
    }
  }
</style>
