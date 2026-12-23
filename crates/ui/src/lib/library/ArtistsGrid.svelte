<script lang="ts">
  import {
    fetchArtistPhoto,
    getAlbumCoverUrl,
    getArtistPhotoUrl,
    listAlbumsPage,
    listArtistsPage,
  } from "../api";
  import Icon from "../Icon.svelte";
  import type { Album, ArtistSortField, ArtistSummary, SortDirection } from "../types";

  interface Props {
    searchQuery: string;
    selectedGenre?: string;
    brokenCovers: Set<string>;
    coverVersions: Record<string, number>;
    onCoverBroken: (albumId: string) => void;
    onSelectAlbum: (albumId: string) => void | Promise<void>;
    onPlayAlbum: (albumId: string, startIndex: number) => void | Promise<void>;
  }

  let {
    searchQuery,
    selectedGenre,
    brokenCovers,
    coverVersions,
    onCoverBroken,
    onSelectAlbum,
    onPlayAlbum,
  }: Props = $props();

  const PAGE_SIZE = 100;

  let artists = $state<ArtistSummary[]>([]);
  let artistsTotal = $state(0);
  let artistsLoading = $state(false);
  let artistsError = $state("");
  let artistSort = $state<ArtistSortField>("name");
  let artistDir = $state<SortDirection>("asc");
  let sentinel = $state<HTMLDivElement | undefined>(undefined);

  let selectedArtist = $state<ArtistSummary | null>(null);
  let artistAlbums = $state<Album[]>([]);
  let artistAlbumsLoading = $state(false);

  let brokenPhotos = $state<Set<string>>(new Set());
  let photoVersions = $state<Record<string, number>>({});
  let attemptedAutoFetch = new Set<string>();
  let fetchingPhoto = $state(false);
  let photoStatus = $state("");

  let reqSeq = 0;

  async function loadArtists(reset: boolean) {
    const seq = ++reqSeq;
    const offset = reset ? 0 : artists.length;
    artistsLoading = true;
    artistsError = "";
    try {
      const page = await listArtistsPage({
        search: searchQuery.trim() || null,
        genre: selectedGenre ?? null,
        sort: artistSort,
        direction: artistDir,
        limit: PAGE_SIZE,
        offset,
      });
      if (seq !== reqSeq) return;
      artists = reset ? page.items : [...artists, ...page.items];
      artistsTotal = page.total;
    } catch (e) {
      if (seq === reqSeq) {
        console.error("listArtistsPage failed", e);
        artistsError = String(e);
      }
    } finally {
      if (seq === reqSeq) artistsLoading = false;
    }
  }

  async function openArtist(artist: ArtistSummary) {
    selectedArtist = artist;
    photoStatus = "";
    artistAlbumsLoading = true;
    try {
      const page = await listAlbumsPage({
        artist: artist.name,
        sort: "year",
        direction: "asc",
        limit: 200,
        offset: 0,
      });
      artistAlbums = page.items;
    } catch (e) {
      console.error("listAlbumsPage for artist failed", e);
      artistAlbums = [];
    } finally {
      artistAlbumsLoading = false;
    }
  }

  function handlePhotoError(artistName: string) {
    const next = new Set(brokenPhotos);
    next.add(artistName);
    brokenPhotos = next;
    // Gentle lazy fetch of artist photo once per session
    const key = artistName.toLowerCase();
    if (!attemptedAutoFetch.has(key)) {
      attemptedAutoFetch.add(key);
      void fetchArtistPhoto(artistName, false)
        .then((found) => {
          if (found) {
            const cleared = new Set(brokenPhotos);
            cleared.delete(artistName);
            brokenPhotos = cleared;
            photoVersions = { ...photoVersions, [artistName]: Date.now() };
          }
        })
        .catch(() => {});
    }
  }

  async function handleManualPhotoFetch(artistName: string) {
    fetchingPhoto = true;
    photoStatus = "";
    try {
      const found = await fetchArtistPhoto(artistName, true);
      if (found) {
        const cleared = new Set(brokenPhotos);
        cleared.delete(artistName);
        brokenPhotos = cleared;
        photoVersions = { ...photoVersions, [artistName]: Date.now() };
        photoStatus = "Foto actualizada en caché.";
      } else {
        photoStatus = "No se encontró foto para este artista.";
      }
    } catch (e) {
      photoStatus = `Error: ${String(e)}`;
    } finally {
      fetchingPhoto = false;
    }
  }

  $effect(() => {
    const q = searchQuery.trim();
    const g = selectedGenre;
    const s = artistSort;
    const d = artistDir;
    void g;
    void s;
    void d;
    selectedArtist = null;
    const timer = setTimeout(() => void loadArtists(true), q ? 200 : 0);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const el = sentinel;
    if (!el || selectedArtist) return;
    const obs = new IntersectionObserver(
      (entries) => {
        if (
          entries.some((entry) => entry.isIntersecting) &&
          !artistsLoading &&
          artists.length < artistsTotal
        ) {
          void loadArtists(false);
        }
      },
      { rootMargin: "500px" },
    );
    obs.observe(el);
    return () => obs.disconnect();
  });

  function artistTheme(name: string): string {
    let hash = 0;
    for (let i = 0; i < name.length; i++) {
      hash = (hash * 31 + name.charCodeAt(i)) >>> 0;
    }
    const hue = 24 + (hash % 36);
    const sat = 18 + (hash % 14);
    return `background: radial-gradient(circle at 30% 25%, hsl(${hue} ${sat}% 26%), hsl(${hue} ${sat}% 13%));`;
  }

  function artistInitials(name: string): string {
    const words = name.trim().split(/\s+/).filter(Boolean);
    if (words.length === 0) return "•";
    if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
    return (words[0][0] + words[1][0]).toUpperCase();
  }

  function yearSpan(artist: ArtistSummary): string {
    if (!artist.first_year) return "";
    if (!artist.last_year || artist.last_year === artist.first_year) return String(artist.first_year);
    return `${artist.first_year}–${artist.last_year}`;
  }
</script>

{#if selectedArtist}
  <div class="artist-detail">
    <button type="button" class="back-btn secondary" onclick={() => (selectedArtist = null)}>
      ← Volver a artistas
    </button>

    <div class="artist-hero">
      <div class="hero-avatar">
        {#if !brokenPhotos.has(selectedArtist.name)}
          <img
            src={getArtistPhotoUrl(selectedArtist.name, 400, photoVersions[selectedArtist.name])}
            alt={selectedArtist.name}
            onerror={() => handlePhotoError(selectedArtist!.name)}
          />
        {:else if selectedArtist.sample_album_ids.length > 0 && !brokenCovers.has(selectedArtist.sample_album_ids[0])}
          <img
            src={getAlbumCoverUrl(
              selectedArtist.sample_album_ids[0],
              400,
              coverVersions[selectedArtist.sample_album_ids[0]],
            )}
            alt={selectedArtist.name}
            onerror={() => onCoverBroken(selectedArtist!.sample_album_ids[0])}
          />
        {:else}
          <div class="avatar-fallback" style={artistTheme(selectedArtist.name)}>
            <span>{artistInitials(selectedArtist.name)}</span>
          </div>
        {/if}
      </div>

      <div class="hero-meta">
        <p class="eyebrow">Artista</p>
        <h3>{selectedArtist.name}</h3>
        <p class="hero-sub">
          {selectedArtist.album_count} álbum{selectedArtist.album_count === 1 ? "" : "es"} ·
          {selectedArtist.track_count} pista{selectedArtist.track_count === 1 ? "" : "s"}
          {#if yearSpan(selectedArtist)} · {yearSpan(selectedArtist)}{/if}
        </p>
        <div class="hero-actions">
          <button
            type="button"
            class="secondary sm"
            disabled={fetchingPhoto}
            onclick={() => void handleManualPhotoFetch(selectedArtist!.name)}
          >
            <Icon name="search" size={13} />
            {fetchingPhoto ? "Buscando foto…" : "Buscar foto de artista"}
          </button>
          {#if photoStatus}
            <span class="photo-status">{photoStatus}</span>
          {/if}
        </div>
      </div>
    </div>

    {#if artistAlbumsLoading}
      <div class="load-sentinel">Cargando discografía…</div>
    {:else}
      <div class="album-grid">
        {#each artistAlbums as alb (alb.id)}
          <div
            class="album-card"
            role="button"
            tabindex="0"
            aria-label={`${alb.title} — ${alb.album_artist}`}
            onclick={() => void onSelectAlbum(alb.id)}
            onkeydown={(e) => e.key === "Enter" && void onSelectAlbum(alb.id)}
          >
            <div class="cover-wrap">
              {#if !brokenCovers.has(alb.id)}
                <img
                  src={getAlbumCoverUrl(alb.id, 400, coverVersions[alb.id])}
                  alt={alb.title}
                  loading="lazy"
                  onerror={() => onCoverBroken(alb.id)}
                />
              {:else}
                <div class="cover-vinyl" style={artistTheme(alb.id)}>
                  <div class="vinyl-disc" aria-hidden="true"></div>
                </div>
              {/if}
              <button
                type="button"
                class="hover-play"
                title="Reproducir álbum"
                aria-label={`Reproducir ${alb.title}`}
                onclick={(e) => {
                  e.stopPropagation();
                  void onPlayAlbum(alb.id, 0);
                }}
              >
                <Icon name="play" size={15} filled />
              </button>
            </div>
            <div class="card-meta">
              <div class="alb-title" title={alb.title}>{alb.title}</div>
              <div class="alb-sub">{alb.year ?? "—"} · {alb.total_tracks} pista{alb.total_tracks === 1 ? "" : "s"}</div>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>
{:else}
  <div class="artists-toolbar">
    <span class="artists-count">{artistsTotal} artista{artistsTotal === 1 ? "" : "s"}</span>
    <span class="sort-group">
      <span class="sort-label">Orden</span>
      <select aria-label="Ordenar artistas" bind:value={artistSort}>
        <option value="name">Nombre</option>
        <option value="albums">Nº álbumes</option>
        <option value="tracks">Nº pistas</option>
        <option value="duration">Duración</option>
      </select>
      <button
        type="button"
        class="secondary sm dir-btn"
        title="Invertir orden"
        aria-label="Invertir orden"
        onclick={() => (artistDir = artistDir === "asc" ? "desc" : "asc")}
      >
        {artistDir === "asc" ? "↑" : "↓"}
      </button>
    </span>
  </div>

  {#if artists.length === 0 && artistsLoading}
    <div class="load-sentinel">Cargando artistas…</div>
  {:else if artists.length === 0 && artistsError}
    <div class="empty-state">
      <h3>Error al cargar artistas</h3>
      <p>{artistsError}</p>
    </div>
  {:else if artists.length === 0}
    <div class="empty-state">
      <h3>No hay artistas</h3>
      <p>No se encontraron artistas con los filtros actuales.</p>
    </div>
  {:else}
    <div class="artist-grid">
      {#each artists as artist (artist.name)}
        <div
          class="artist-card"
          role="button"
          tabindex="0"
          aria-label={artist.name}
          onclick={() => void openArtist(artist)}
          onkeydown={(e) => e.key === "Enter" && void openArtist(artist)}
        >
          <div class="artist-avatar">
            {#if !brokenPhotos.has(artist.name)}
              <img
                src={getArtistPhotoUrl(artist.name, 300, photoVersions[artist.name])}
                alt={artist.name}
                loading="lazy"
                onerror={() => handlePhotoError(artist.name)}
              />
            {:else if artist.sample_album_ids.length >= 4 && artist.sample_album_ids.slice(0, 4).every((id) => !brokenCovers.has(id))}
              <div class="collage-2x2">
                {#each artist.sample_album_ids.slice(0, 4) as albumId (albumId)}
                  <img
                    src={getAlbumCoverUrl(albumId, 200, coverVersions[albumId])}
                    alt=""
                    loading="lazy"
                    onerror={() => onCoverBroken(albumId)}
                  />
                {/each}
              </div>
            {:else if artist.sample_album_ids.length > 0 && !brokenCovers.has(artist.sample_album_ids[0])}
              <img
                src={getAlbumCoverUrl(
                  artist.sample_album_ids[0],
                  300,
                  coverVersions[artist.sample_album_ids[0]],
                )}
                alt={artist.name}
                loading="lazy"
                onerror={() => onCoverBroken(artist.sample_album_ids[0])}
              />
            {:else}
              <div class="avatar-fallback" style={artistTheme(artist.name)}>
                <span>{artistInitials(artist.name)}</span>
              </div>
            {/if}
          </div>
          <div class="artist-name" title={artist.name}>{artist.name}</div>
          <div class="artist-sub">
            {artist.album_count} álbum{artist.album_count === 1 ? "" : "es"}
            {#if artist.first_year} · {artist.first_year}{/if}
          </div>
        </div>
      {/each}
    </div>
    {#if artists.length < artistsTotal}
      <div class="load-sentinel" bind:this={sentinel}>
        {artistsLoading ? "Cargando…" : `Mostrando ${artists.length} de ${artistsTotal}`}
      </div>
    {/if}
  {/if}
{/if}

<style>
  .artists-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .artists-count {
    font-size: 0.76rem;
    color: var(--text-muted);
  }

  .sort-group {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }

  .sort-label {
    font-size: 0.64rem;
    font-weight: 700;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .sort-group select {
    font-size: 0.78rem;
    padding: 0.34rem 1.8rem 0.34rem 0.65rem;
    min-width: 130px;
  }

  .dir-btn {
    padding: 0.3rem 0.5rem;
    font-family: var(--font-mono);
    min-width: 32px;
  }

  .artist-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 1.15rem 0.9rem;
    padding-top: 0.15rem;
  }

  .artist-card {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    text-align: left;
    cursor: pointer;
    padding: 0;
    border-radius: 8px;
    content-visibility: auto;
    contain-intrinsic-size: auto 200px;
    transition: transform 0.18s ease;
  }

  .artist-card:hover,
  .artist-card:focus-visible {
    transform: translateY(-2px);
    outline: none;
  }

  .artist-avatar {
    width: 100%;
    aspect-ratio: 1 / 1;
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg-surface);
    box-shadow: 0 8px 22px rgba(0, 0, 0, 0.36);
    margin-bottom: 0.52rem;
    position: relative;
    transition: box-shadow 0.2s ease, transform 0.25s ease;
  }

  .artist-card:hover .artist-avatar {
    box-shadow: 0 14px 30px rgba(0, 0, 0, 0.52);
  }

  .artist-card:hover .artist-avatar img {
    transform: scale(1.03);
  }

  .artist-avatar img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    transition: transform 0.3s ease;
  }

  .collage-2x2 {
    width: 100%;
    height: 100%;
    display: grid;
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
  }

  .avatar-fallback {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    font-family: var(--font-display);
    font-size: 1.9rem;
    font-weight: 500;
    letter-spacing: 0.04em;
    color: rgba(241, 229, 211, 0.8);
  }

  .artist-name {
    font-size: 0.88rem;
    font-weight: 600;
    max-width: 100%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .artist-sub {
    font-size: 0.74rem;
    color: var(--text-secondary);
    margin-top: 0.16rem;
  }

  .artist-detail {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }

  .back-btn {
    align-self: flex-start;
    font-size: 0.78rem;
    padding: 0.35rem 0.75rem;
  }

  .artist-hero {
    display: flex;
    align-items: center;
    gap: 1.4rem;
    padding: 1.15rem 1.3rem;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg);
  }

  .hero-avatar {
    width: 112px;
    height: 112px;
    border-radius: 10px;
    overflow: hidden;
    flex-shrink: 0;
    box-shadow: 0 10px 26px rgba(0, 0, 0, 0.42);
  }

  .hero-avatar img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .hero-meta h3 {
    margin: 0.08rem 0 0.25rem;
    font-family: var(--font-display);
    font-size: 1.55rem;
    font-weight: 600;
  }

  .hero-sub {
    margin: 0;
    font-size: 0.82rem;
    color: var(--text-secondary);
  }

  .hero-actions {
    display: flex;
    align-items: center;
    gap: 0.65rem;
    margin-top: 0.75rem;
    flex-wrap: wrap;
  }

  .photo-status {
    font-size: 0.74rem;
    color: var(--text-secondary);
  }

  .album-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(176px, 1fr));
    gap: 1.35rem 1.1rem;
  }

  .album-card {
    background: transparent;
    border: 0;
    overflow: visible;
    cursor: pointer;
    transition: transform 0.2s ease;
  }

  .album-card:hover,
  .album-card:focus-visible {
    transform: translateY(-2px);
    outline: none;
  }

  .cover-wrap {
    position: relative;
    aspect-ratio: 1 / 1;
    background: var(--bg-surface);
    border-radius: 10px;
    overflow: hidden;
    box-shadow: 0 8px 22px rgba(0, 0, 0, 0.34);
  }

  .cover-wrap img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    transition: transform 0.35s ease;
  }

  .album-card:hover .cover-wrap img {
    transform: scale(1.035);
  }

  .cover-vinyl {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .vinyl-disc {
    width: 60%;
    height: 60%;
    border-radius: 50%;
    background:
      radial-gradient(circle, #c9a06a 0 13%, #1b1712 14% 23%, rgba(255, 255, 255, 0.08) 24% 25.5%, #120f0c 26% 100%);
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.5);
    opacity: 0.92;
  }

  .hover-play {
    position: absolute;
    right: 0.6rem;
    bottom: 0.6rem;
    width: 40px;
    height: 40px;
    padding: 0;
    border-radius: 50%;
    opacity: 0;
    transform: translateY(6px);
    transition: opacity 0.18s ease, transform 0.18s ease;
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.5);
  }

  .album-card:hover .hover-play,
  .album-card:focus-within .hover-play {
    opacity: 1;
    transform: translateY(0);
  }

  .card-meta {
    padding: 0.62rem 0.15rem 0;
  }

  .alb-title {
    font-size: 0.87rem;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .alb-sub {
    font-size: 0.75rem;
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-top: 0.16rem;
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

  .sm {
    padding: 0.3rem 0.65rem;
    font-size: 0.74rem;
  }
</style>
