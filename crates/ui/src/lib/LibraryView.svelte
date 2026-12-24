<script lang="ts">
  import { onMount } from "svelte";
  import {
    addTracksToPlaylist,
    enqueueTracks,
    getAlbum,
    listAlbumsPage,
    listFacets,
    listLibraryRoots,
    listPlaylists,
    listTracksPage,
    playAlbum,
    playTracks,
    scanLibrary,
    setFavorite,
    setRating,
    subscribeEvents,
  } from "./api";
  import CoverArt from "./components/CoverArt.svelte";
  import Icon from "./Icon.svelte";
  import AlbumDetailPanel from "./library/AlbumDetailPanel.svelte";
  import ArtistsGrid from "./library/ArtistsGrid.svelte";
  import GenrePicker from "./library/GenrePicker.svelte";
  import GenresView from "./library/GenresView.svelte";
  import GroupedAlbumsView from "./library/GroupedAlbumsView.svelte";
  import { codecLabel, isLosslessCodec } from "./library/codecs";
  import {
    markAlbumCoverBroken,
    markAlbumCoverUpdated,
  } from "./stores/covers.svelte";
  import { settingsStore } from "./stores/settings.svelte";
  import type {
    Album,
    AlbumQuery,
    AlbumSortField,
    AlbumWithTracks,
    LibraryFacets,
    LibraryRoot,
    Playlist,
    SortDirection,
    TrackListItem,
    TrackQuery,
    TrackSortField,
  } from "./types";

  type LibraryViewMode = "albums" | "grouped" | "artists" | "tracks" | "genres";

  interface Props {
    viewMode: LibraryViewMode;
    onChangeViewMode: (mode: LibraryViewMode) => void;
    onOpenInEditor: (paths: string[]) => void;
    onPlaybackStarted: () => void;
  }

  let { viewMode, onChangeViewMode, onOpenInEditor, onPlaybackStarted }: Props = $props();

  const PAGE_SIZE = 100;

  const savedDensity = localStorage.getItem("sc.wallDensity");
  const initialDensity: "s" | "m" | "l" =
    savedDensity === "s" || savedDensity === "l" ? savedDensity : "m";

  let query = $state("");
  let wallDensity = $state<"s" | "m" | "l">(initialDensity);

  function setWallDensity(density: "s" | "m" | "l") {
    wallDensity = density;
    localStorage.setItem("sc.wallDensity", density);
  }

  const savedGenre = localStorage.getItem("sc.activeGenre") || undefined;
  let selectedGenre = $state<string | undefined>(savedGenre);

  function setGlobalGenre(genre: string | undefined) {
    selectedGenre = genre;
    if (genre) localStorage.setItem("sc.activeGenre", genre);
    else localStorage.removeItem("sc.activeGenre");
  }
  let yearFilter = $state<number | undefined>(undefined);
  let formatFilter = $state<string | undefined>(undefined);
  let losslessOnly = $state(false);
  let favoritesOnly = $state(false);
  let albumSort = $state<AlbumSortField>("artist");
  let albumDir = $state<SortDirection>("asc");
  const tableColMap = $derived.by(() => {
    const map = new Map<string, boolean>();
    for (const c of settingsStore.value.tables.columns) {
      map.set(c.id, c.visible);
    }
    return map;
  });

  function showTrackCol(id: string, fallback = true): boolean {
    return tableColMap.get(id) ?? fallback;
  }

  let trackSort = $state<TrackSortField>("album");
  let trackDir = $state<SortDirection>("asc");

  let albums = $state<Album[]>([]);
  let albumsTotal = $state(0);
  let albumsLoading = $state(false);
  let albumsError = $state("");
  let facets = $state<LibraryFacets>({ genres: [], years: [], formats: [] });
  let tracks = $state<TrackListItem[]>([]);
  let tracksTotal = $state(0);
  let tracksLoading = $state(false);
  let tracksError = $state("");

  const viewTitle = $derived(
    viewMode === "grouped"
      ? "Agrupada"
      : viewMode === "artists"
        ? "Artistas"
        : viewMode === "tracks"
          ? "Pistas"
          : viewMode === "genres"
            ? selectedGenre ?? "Géneros"
            : selectedGenre ?? "Álbumes",
  );

  const viewCount = $derived(
    viewMode === "tracks"
      ? tracksTotal
      : viewMode === "genres" && !selectedGenre
        ? facets.genres.length
        : albumsTotal,
  );

  let selectedTrackIds = $state<Set<string>>(new Set());
  let selectedAlbum = $state<AlbumWithTracks | null>(null);
  let brokenCovers = $state<Set<string>>(new Set());
  let coverVersions = $state<Record<string, number>>({});

  function handleCoverBroken(albumId: string) {
    if (!brokenCovers.has(albumId)) {
      const next = new Set(brokenCovers);
      next.add(albumId);
      brokenCovers = next;
    }
    markAlbumCoverBroken(albumId, true);
  }

  function markCoverUpdated(albumId: string, version: number) {
    if (brokenCovers.has(albumId)) {
      const next = new Set(brokenCovers);
      next.delete(albumId);
      brokenCovers = next;
    }
    coverVersions = { ...coverVersions, [albumId]: version };
    markAlbumCoverUpdated(albumId, version);
  }
  let albumsSentinel = $state<HTMLDivElement | undefined>(undefined);
  let tracksSentinel = $state<HTMLDivElement | undefined>(undefined);

  let showScanBar = $state(false);
  let scanPath = $state("");
  let libraryRoots = $state<LibraryRoot[]>([]);
  let scanning = $state(false);
  let scanStatus = $state("");
  let scanTotal = $state(0);
  let scanIndexed = $state(0);
  let scanFound = $state(0);
  const scanPercent = $derived(
    scanTotal > 0 ? Math.min(100, Math.round((scanIndexed / scanTotal) * 100)) : 0,
  );

  let playlists = $state<Playlist[]>([]);
  let playlistTargetId = $state("");
  let playlistMsg = $state("");
  const staticPlaylists = $derived(playlists.filter((playlist) => playlist.kind === "static"));

  let albumReqSeq = 0;
  let trackReqSeq = 0;
  let trackAbort: AbortController | null = null;

  function filterValues() {
    return {
      genre: selectedGenre ?? null,
      year_min: yearFilter ?? null,
      year_max: yearFilter ?? null,
      format: formatFilter ?? null,
      lossless: losslessOnly ? true : null,
      favorites_only: favoritesOnly,
    };
  }

  function albumQuery(offset: number): AlbumQuery {
    return { ...filterValues(), sort: albumSort, direction: albumDir, limit: PAGE_SIZE, offset };
  }

  function trackQuery(offset: number, searchText: string): TrackQuery {
    const effectiveSort: TrackSortField =
      searchText && trackSort === "album" ? "relevance" : trackSort;
    return {
      ...filterValues(),
      search: searchText || null,
      sort: effectiveSort,
      direction: trackDir,
      limit: PAGE_SIZE,
      offset,
    };
  }

  async function loadFacets() {
    try {
      facets = await listFacets();
    } catch {
      // Facets are optional; the library still lists without them.
    }
  }

  async function loadPlaylists() {
    try {
      playlists = await listPlaylists();
      if (!playlistTargetId && staticPlaylists.length > 0) {
        playlistTargetId = staticPlaylists[0].id;
      }
    } catch {
      // Playlists are optional for the library view.
    }
  }

  async function loadAlbums(reset: boolean) {
    const seq = ++albumReqSeq;
    const offset = reset ? 0 : albums.length;
    albumsLoading = true;
    albumsError = "";
    try {
      const page = await listAlbumsPage(albumQuery(offset));
      if (seq !== albumReqSeq) return;
      albums = reset ? page.items : [...albums, ...page.items];
      albumsTotal = page.total;
    } catch (e) {
      if (seq === albumReqSeq) {
        console.error("listAlbumsPage failed", e);
        albumsError = String(e);
      }
    } finally {
      if (seq === albumReqSeq) albumsLoading = false;
    }
  }

  async function loadTracks(reset: boolean, searchText: string) {
    const seq = ++trackReqSeq;
    trackAbort?.abort();
    const controller = new AbortController();
    trackAbort = controller;
    const offset = reset ? 0 : tracks.length;
    tracksLoading = true;
    tracksError = "";
    try {
      const page = await listTracksPage(trackQuery(offset, searchText), controller.signal);
      if (seq !== trackReqSeq) return;
      tracks = reset ? page.items : [...tracks, ...page.items];
      tracksTotal = page.total;
      if (reset) selectedTrackIds = new Set();
    } catch (e) {
      if (seq === trackReqSeq && !(e instanceof DOMException && e.name === "AbortError")) {
        console.error("listTracksPage failed", e);
        tracksError = String(e);
      }
    } finally {
      if (seq === trackReqSeq) tracksLoading = false;
    }
  }

  export async function refresh() {
    await Promise.all([loadFacets(), loadAlbums(true), loadTracks(true, query.trim())]);
  }

  async function loadRoots() {
    try {
      libraryRoots = await listLibraryRoots();
      if (!scanPath && libraryRoots.length > 0) {
        scanPath = libraryRoots[0].root_path;
      }
    } catch {
      // Library roots are optional; scanning still works with a manual path.
    }
  }

  function rootDisplayName(root: LibraryRoot): string {
    if (root.label) return root.label;
    const parts = root.root_path.split("/").filter(Boolean);
    return parts.length > 0 ? parts[parts.length - 1] : root.root_path;
  }

  $effect(() => {
    const filters = filterValues();
    const ordering = `${albumSort}|${albumDir}`;
    const mode = viewMode;
    const searching = query.trim().length > 0;
    void filters;
    void ordering;
    if ((mode === "albums" || mode === "grouped" || (mode === "genres" && selectedGenre)) && !searching) {
      void loadAlbums(true);
    }
  });

  $effect(() => {
    const filters = filterValues();
    const ordering = `${trackSort}|${trackDir}`;
    const searchText = query.trim();
    const mode = viewMode;
    void filters;
    void ordering;
    if (mode !== "tracks" && searchText.length === 0) return;
    const timer = setTimeout(
      () => {
        void loadTracks(true, searchText);
      },
      searchText.length > 0 ? 220 : 0,
    );
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const el = albumsSentinel;
    if (!el) return;
    const obs = new IntersectionObserver(
      (entries) => {
        if (
          entries.some((entry) => entry.isIntersecting) &&
          !albumsLoading &&
          albums.length < albumsTotal
        ) {
          void loadAlbums(false);
        }
      },
      { rootMargin: "500px" },
    );
    obs.observe(el);
    return () => obs.disconnect();
  });

  $effect(() => {
    const el = tracksSentinel;
    if (!el) return;
    const searchText = query.trim();
    const obs = new IntersectionObserver(
      (entries) => {
        if (
          entries.some((entry) => entry.isIntersecting) &&
          !tracksLoading &&
          tracks.length < tracksTotal
        ) {
          void loadTracks(false, searchText);
        }
      },
      { rootMargin: "500px" },
    );
    obs.observe(el);
    return () => obs.disconnect();
  });

  onMount(() => {
    void loadFacets();
    void loadRoots();
    void loadPlaylists();
    let cleanup = () => {};
    void subscribeEvents((ev) => {
      if (ev.type === "LibraryScanDiscovery") {
        const p = ev.payload as { found_files?: number };
        if (typeof p.found_files === "number") scanFound = p.found_files;
      }
      if (ev.type === "LibraryScanProgress") {
        const p = ev.payload as { scanned_files?: number; indexed_tracks?: number };
        if (typeof p.scanned_files === "number") scanTotal = p.scanned_files;
        if (typeof p.indexed_tracks === "number") scanIndexed = p.indexed_tracks;
      }
    }).then((fn) => {
      cleanup = fn;
    });
    return () => cleanup();
  });

  async function handleScan() {
    if (!scanPath.trim()) return;
    scanning = true;
    scanTotal = 0;
    scanIndexed = 0;
    scanFound = 0;
    scanStatus = "Buscando archivos en la ruta...";
    try {
      const res = await scanLibrary(scanPath.trim());
      scanStatus = `Indexadas ${res.indexed_tracks} pista(s).`;
      await Promise.all([refresh(), loadRoots()]);
    } catch (e) {
      scanStatus = `Error: ${String(e)}`;
    } finally {
      scanning = false;
    }
  }

  async function openAlbumDetail(albumId: string) {
    selectedAlbum = await getAlbum(albumId);
  }

  async function handlePlayAlbum(albumId: string, startIndex = 0) {
    await playAlbum(albumId, startIndex);
    onPlaybackStarted();
  }

  function fmtDur(ms: number): string {
    const s = Math.floor(ms / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }

  function toggleAlbumSort(field: AlbumSortField) {
    if (albumSort === field) {
      albumDir = albumDir === "asc" ? "desc" : "asc";
    } else {
      albumSort = field;
      albumDir = field === "added_at" || field === "year" ? "desc" : "asc";
    }
  }

  function toggleTrackSort(field: TrackSortField) {
    if (trackSort === field) {
      trackDir = trackDir === "asc" ? "desc" : "asc";
    } else {
      trackSort = field;
      trackDir = field === "added_at" || field === "year" || field === "play_count" ? "desc" : "asc";
    }
  }

  function sortArrow(field: string, active: string, dir: SortDirection): string {
    if (field !== active) return "";
    return dir === "asc" ? "↑" : "↓";
  }

  type SnippetPart = { text: string; hl: boolean };

  function snippetParts(snippet: string): SnippetPart[] {
    const parts: SnippetPart[] = [];
    let rest = snippet;
    while (rest.length > 0) {
      const open = rest.indexOf("⟪");
      if (open === -1) {
        parts.push({ text: rest, hl: false });
        break;
      }
      const close = rest.indexOf("⟫", open + 1);
      if (close === -1) {
        parts.push({ text: rest, hl: false });
        break;
      }
      if (open > 0) parts.push({ text: rest.slice(0, open), hl: false });
      parts.push({ text: rest.slice(open + 1, close), hl: true });
      rest = rest.slice(close + 1);
    }
    return parts;
  }

  const selectedItems = $derived(tracks.filter((track) => selectedTrackIds.has(track.id)));

  function toggleTrackSelection(trackId: string) {
    const next = new Set(selectedTrackIds);
    if (next.has(trackId)) next.delete(trackId);
    else next.add(trackId);
    selectedTrackIds = next;
  }

  function toggleSelectAllLoaded() {
    if (tracks.length > 0 && selectedTrackIds.size === tracks.length) {
      selectedTrackIds = new Set();
      return;
    }
    selectedTrackIds = new Set(tracks.map((track) => track.id));
  }

  async function playSelected() {
    if (selectedItems.length === 0) return;
    await playTracks(
      selectedItems.map((track) => track.id),
      0,
    );
    onPlaybackStarted();
  }

  function editSelected() {
    if (selectedItems.length === 0) return;
    onOpenInEditor(selectedItems.map((track) => track.file_path));
  }

  async function addSelectedToPlaylist() {
    if (!playlistTargetId || selectedItems.length === 0) return;
    playlistMsg = "";
    try {
      const updated = await addTracksToPlaylist(
        playlistTargetId,
        selectedItems.map((track) => track.id),
      );
      playlistMsg = `Añadidas ${selectedItems.length} pista(s) a "${updated.playlist.name}".`;
      await loadPlaylists();
    } catch (e) {
      playlistMsg = `Error: ${String(e)}`;
    }
  }

  async function addToQueue(trackIds: string[], playNext: boolean) {
    if (trackIds.length === 0) return;
    try {
      await enqueueTracks(trackIds, playNext);
      onPlaybackStarted();
    } catch (e) {
      console.error("enqueueTracks failed", e);
    }
  }

  async function toggleFavorite(item: TrackListItem) {
    const next = !item.favorite;
    try {
      await setFavorite("track", item.id, next);
      tracks = tracks.map((track) =>
        track.id === item.id ? { ...track, favorite: next } : track,
      );
      if (favoritesOnly && !next) {
        tracks = tracks.filter((track) => track.id !== item.id);
        tracksTotal = Math.max(0, tracksTotal - 1);
      }
    } catch (e) {
      console.error("setFavorite failed", e);
    }
  }

  async function changeRating(item: TrackListItem, raw: string) {
    const value = Number(raw);
    const rating = value <= 0 ? null : value;
    try {
      await setRating("track", item.id, rating);
      tracks = tracks.map((track) =>
        track.id === item.id ? { ...track, rating } : track,
      );
    } catch (e) {
      console.error("setRating failed", e);
    }
  }

  const COVER_THEMES: Array<[string, string]> = [
    ["#3e3328", "#1d1813"],
    ["#2f3a34", "#151a17"],
    ["#3a303a", "#19151a"],
    ["#3f3827", "#1a1710"],
    ["#2c3844", "#13181d"],
    ["#42312a", "#1c1411"],
  ];

  function coverTheme(seed: string): string {
    let hash = 0;
    for (let i = 0; i < seed.length; i++) {
      hash = (hash * 31 + seed.charCodeAt(i)) >>> 0;
    }
    const [from, to] = COVER_THEMES[hash % COVER_THEMES.length];
    return `background: radial-gradient(circle at 30% 20%, ${from}, ${to});`;
  }
</script>

<div class="library-view">
  <header class="view-head compact-head">
    <div class="head-title-block">
      {#if selectedGenre && viewMode === "genres"}
        <button
          type="button"
          class="secondary sm"
          onclick={() => setGlobalGenre(undefined)}
        >
          ← Géneros
        </button>
      {/if}
      <h2 class="view-title">{viewTitle}</h2>
      <span class="count-chip">{viewCount}</span>
    </div>
    <div class="search-wrap inline-search">
      <span class="search-icon" aria-hidden="true"><Icon name="search" size={14} /></span>
      <input
        type="search"
        bind:value={query}
        placeholder="Buscar artistas, álbumes, pistas, sellos o estilos…"
        aria-label="Buscar en la biblioteca"
      />
    </div>
    <div class="header-actions">
      {#if (viewMode === "albums" || (viewMode === "genres" && selectedGenre)) && !query.trim()}
        <div class="density-toggle" role="group" aria-label="Tamaño de portadas">
          <button
            type="button"
            class:active={wallDensity === "s"}
            title="Muro denso"
            onclick={() => setWallDensity("s")}
          >
            S
          </button>
          <button
            type="button"
            class:active={wallDensity === "m"}
            title="Tamaño medio"
            onclick={() => setWallDensity("m")}
          >
            M
          </button>
          <button
            type="button"
            class:active={wallDensity === "l"}
            title="Portadas grandes"
            onclick={() => setWallDensity("l")}
          >
            L
          </button>
        </div>
      {/if}
      <button
        class="secondary scan-toggle"
        class:active={showScanBar}
        onclick={() => (showScanBar = !showScanBar)}
        title="Escanear biblioteca en el NAS"
      >
        <Icon name="folder" size={14} />
        Escanear
      </button>
    </div>
  </header>

  {#if showScanBar}
    <div class="scan-bar">
      {#if libraryRoots.length > 0}
        <div class="scan-roots">
          {#each libraryRoots as root (root.root_path)}
            <button
              type="button"
              class="pill"
              class:active={scanPath === root.root_path}
              title={root.root_path}
              onclick={() => (scanPath = root.root_path)}
            >
              {rootDisplayName(root)}
            </button>
          {/each}
        </div>
      {/if}
      <div class="scan-input-row">
        <input type="text" bind:value={scanPath} placeholder="/ruta/a/tu/biblioteca" />
        <button onclick={handleScan} disabled={scanning}>
          {scanning ? "Escaneando…" : "Iniciar escaneo"}
        </button>
      </div>
      {#if scanning}
        <div class="scan-progress">
          <div class="scan-progress-track">
            <div
              class="scan-progress-fill"
              class:indeterminate={scanTotal === 0}
              style={scanTotal > 0 ? `width: ${scanPercent}%` : undefined}
            ></div>
          </div>
          <div class="scan-progress-meta">
            {#if scanTotal > 0}
              <span>
                Indexadas <strong>{scanIndexed}</strong> de <strong>{scanTotal}</strong> pistas ·
                faltan <strong>{Math.max(0, scanTotal - scanIndexed)}</strong>
              </span>
              <span class="mono">{scanPercent}%</span>
            {:else}
              <span>
                Recorriendo carpetas…
                {#if scanFound > 0}<strong>{scanFound}</strong> pistas encontradas{/if}
              </span>
            {/if}
          </div>
        </div>
      {:else if scanStatus}
        <span class="scan-msg">{scanStatus}</span>
      {/if}
    </div>
  {/if}

  {#if !(viewMode === "genres" && !selectedGenre) && viewMode !== "grouped"}
    <div class="filters-bar">
      <div class="filter-controls">
        {#if facets.genres.length > 0 && viewMode !== "genres"}
          <GenrePicker
            genres={facets.genres}
            {selectedGenre}
            onSelect={setGlobalGenre}
          />
        {/if}
      <select aria-label="Filtrar por año" bind:value={yearFilter}>
        <option value={undefined}>Todos los años</option>
        {#each facets.years as y (y.year)}
          <option value={y.year}>{y.year} ({y.count})</option>
        {/each}
      </select>
      <select aria-label="Filtrar por formato" bind:value={formatFilter}>
        <option value={undefined}>Todos los formatos</option>
        {#each facets.formats as f (`${f.format}-${f.is_lossless}`)}
          <option value={f.format}>{f.format} ({f.count})</option>
        {/each}
      </select>
      <button
        type="button"
        class="pill"
        class:active={losslessOnly}
        aria-pressed={losslessOnly}
        onclick={() => (losslessOnly = !losslessOnly)}
      >
        Solo lossless
      </button>
      <button
        type="button"
        class="pill"
        class:active={favoritesOnly}
        aria-pressed={favoritesOnly}
        onclick={() => (favoritesOnly = !favoritesOnly)}
      >
        ♥ Solo favoritos
      </button>
      {#if (viewMode === "albums" || (viewMode === "genres" && selectedGenre)) && !query.trim()}
        <span class="sort-group">
          <span class="sort-label">Orden</span>
          <select aria-label="Ordenar álbumes" bind:value={albumSort}>
            <option value="artist">Artista</option>
            <option value="title">Título</option>
            <option value="year">Año</option>
            <option value="added_at">Añadidos</option>
            <option value="tracks">Nº pistas</option>
            <option value="duration">Duración</option>
          </select>
          <button
            type="button"
            class="secondary sm dir-btn"
            title="Invertir orden"
            aria-label="Invertir orden"
            onclick={() => (albumDir = albumDir === "asc" ? "desc" : "asc")}
          >
            {albumDir === "asc" ? "↑" : "↓"}
          </button>
        </span>
      {/if}
    </div>
  </div>
  {/if}

  {#if viewMode === "genres" && !selectedGenre}
    <GenresView
      genres={facets.genres}
      searchQuery={query}
      onSelectGenre={(name) => {
        setGlobalGenre(name);
        onChangeViewMode("albums");
      }}
    />
  {:else if viewMode === "artists"}
    <ArtistsGrid
      searchQuery={query}
      {selectedGenre}
      {brokenCovers}
      {coverVersions}
      onCoverBroken={handleCoverBroken}
      onSelectAlbum={openAlbumDetail}
      onPlayAlbum={handlePlayAlbum}
    />
  {:else if viewMode === "grouped"}
    <GroupedAlbumsView
      genres={facets.genres}
      searchQuery={query}
      selectedGenre={selectedGenre ?? null}
      onSelectGenre={(name) => setGlobalGenre(name ?? undefined)}
      onSelectAlbum={openAlbumDetail}
      onPlayAlbum={handlePlayAlbum}
    />
  {:else if query.trim() || viewMode === "tracks"}
    {#if selectedItems.length > 0}
      <div class="selection-bar">
        <span>
          {selectedItems.length} pista{selectedItems.length === 1 ? "" : "s"} seleccionada{selectedItems.length === 1 ? "" : "s"}
        </span>
        <div class="selection-actions">
          <button type="button" onclick={() => void playSelected()}>
            <Icon name="play" size={12} filled /> Reproducir
          </button>
          <button
            type="button"
            class="secondary"
            onclick={() => void addToQueue(selectedItems.map((track) => track.id), true)}
          >
            <Icon name="next" size={12} /> Reproducir siguiente
          </button>
          <button
            type="button"
            class="secondary"
            onclick={() => void addToQueue(selectedItems.map((track) => track.id), false)}
          >
            <Icon name="list" size={12} /> Añadir a cola
          </button>
          {#if staticPlaylists.length > 0}
            <span class="playlist-add">
              <select aria-label="Lista de destino" bind:value={playlistTargetId}>
                {#each staticPlaylists as playlist (playlist.id)}
                  <option value={playlist.id}>{playlist.name}</option>
                {/each}
              </select>
              <button
                type="button"
                class="secondary"
                onclick={() => void addSelectedToPlaylist()}
              >
                <Icon name="heart" size={12} /> Añadir a lista
              </button>
            </span>
          {/if}
          <button type="button" class="secondary" onclick={editSelected}>
            <Icon name="edit" size={12} /> Editar en Tag Editor
          </button>
          <button type="button" class="secondary" onclick={() => (selectedTrackIds = new Set())}>
            Limpiar
          </button>
        </div>
        {#if playlistMsg}
          <span class="playlist-msg">{playlistMsg}</span>
        {/if}
      </div>
    {/if}
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th class="col-check">
              <input
                type="checkbox"
                aria-label="Seleccionar todas las pistas cargadas"
                checked={tracks.length > 0 && selectedTrackIds.size === tracks.length}
                onchange={toggleSelectAllLoaded}
              />
            </th>
            {#if showTrackCol("title")}
            <th>
              <button type="button" class="sort-head" onclick={() => toggleTrackSort("title")}>
                Pista {sortArrow("title", trackSort, trackDir)}
              </button>
            </th>
            {/if}
            {#if showTrackCol("artist")}
            <th>
              <button type="button" class="sort-head" onclick={() => toggleTrackSort("artist")}>
                Artista {sortArrow("artist", trackSort, trackDir)}
              </button>
            </th>
            {/if}
            {#if showTrackCol("album")}
            <th>
              <button type="button" class="sort-head" onclick={() => toggleTrackSort("album")}>
                Álbum {sortArrow("album", trackSort, trackDir)}
              </button>
            </th>
            {/if}
            {#if showTrackCol("year")}
            <th>
              <button type="button" class="sort-head" onclick={() => toggleTrackSort("year")}>
                Año {sortArrow("year", trackSort, trackDir)}
              </button>
            </th>
            {/if}
            {#if showTrackCol("duration")}
            <th>
              <button type="button" class="sort-head" onclick={() => toggleTrackSort("duration")}>
                Dur. {sortArrow("duration", trackSort, trackDir)}
              </button>
            </th>
            {/if}
            <th>Fav.</th>
            <th>Val.</th>
            {#if showTrackCol("codec", true)}
            <th>Códec</th>
            {/if}
            {#if showTrackCol("bitrate", false)}
            <th>Bitrate</th>
            {/if}
            <th></th>
          </tr>
        </thead>
        <tbody>
          {#each tracks as item (item.id)}
            <tr class:selected={selectedTrackIds.has(item.id)}>
              <td class="col-check">
                <input
                  type="checkbox"
                  aria-label={`Seleccionar ${item.title}`}
                  checked={selectedTrackIds.has(item.id)}
                  onchange={() => toggleTrackSelection(item.id)}
                />
              </td>
              {#if showTrackCol("title")}
              <td class="cell-strong track-cell">
                <div class="tr-title-line">{item.title}</div>
                {#if item.snippet}
                  <div class="tr-snippet">
                    {#each snippetParts(item.snippet) as part, idx (idx)}
                      {#if part.hl}<mark>{part.text}</mark>{:else}{part.text}{/if}
                    {/each}
                  </div>
                {/if}
              </td>
              {/if}
              {#if showTrackCol("artist")}
              <td>{item.artist}</td>
              {/if}
              {#if showTrackCol("album")}
              <td>
                <button
                  type="button"
                  class="link-btn"
                  title="Ver álbum"
                  onclick={() => void openAlbumDetail(item.album_id)}
                >
                  {item.album_title}
                </button>
              </td>
              {/if}
              {#if showTrackCol("year")}
              <td class="mono">{item.year ?? "—"}</td>
              {/if}
              {#if showTrackCol("duration")}
              <td class="mono">{fmtDur(item.duration_ms)}</td>
              {/if}
              <td class="fav-cell">
                <button
                  type="button"
                  class="fav-btn"
                  class:active={item.favorite}
                  title={item.favorite ? "Quitar de favoritos" : "Añadir a favoritos"}
                  aria-label={item.favorite
                    ? `Quitar ${item.title} de favoritos`
                    : `Añadir ${item.title} a favoritos`}
                  onclick={() => void toggleFavorite(item)}
                >
                  <Icon name="heart" size={14} filled={item.favorite} />
                </button>
              </td>
              <td class="rating-cell">
                <select
                  aria-label={`Valoración de ${item.title}`}
                  value={item.rating ?? 0}
                  onchange={(e) => void changeRating(item, e.currentTarget.value)}
                >
                  <option value={0}>—</option>
                  <option value={1}>★</option>
                  <option value={2}>★★</option>
                  <option value={3}>★★★</option>
                  <option value={4}>★★★★</option>
                  <option value={5}>★★★★★</option>
                </select>
              </td>
              {#if showTrackCol("codec", true)}
              <td>
                <span class="badge" class:lossless={isLosslessCodec(item.codec)}
                  >{codecLabel(item.codec)}</span
                >
              </td>
              {/if}
              {#if showTrackCol("bitrate", false)}
              <td class="mono">{item.bitrate_kbps != null ? `${item.bitrate_kbps} kbps` : "—"}</td>
              {/if}
              <td class="row-actions">
                <button
                  type="button"
                  class="secondary sm icon-only"
                  title="Reproducir álbum"
                  aria-label={`Reproducir ${item.album_title}`}
                  onclick={() => void handlePlayAlbum(item.album_id, 0)}
                >
                  <Icon name="play" size={12} filled />
                </button>
                <button
                  type="button"
                  class="secondary sm icon-only"
                  title="Reproducir siguiente"
                  aria-label={`Reproducir ${item.title} a continuación`}
                  onclick={() => void addToQueue([item.id], true)}
                >
                  <Icon name="next" size={12} />
                </button>
                <button
                  type="button"
                  class="secondary sm icon-only"
                  title="Añadir a la cola"
                  aria-label={`Añadir ${item.title} a la cola`}
                  onclick={() => void addToQueue([item.id], false)}
                >
                  <Icon name="list" size={12} />
                </button>
                <button
                  type="button"
                  class="secondary sm"
                  onclick={() => onOpenInEditor([item.file_path])}
                >
                  <Icon name="edit" size={12} />
                  Editar
                </button>
              </td>
            </tr>
          {:else}
            <tr>
              <td colspan="10" class="empty">
                {tracksLoading ? "Cargando pistas…" : tracksError ? `Error al cargar pistas: ${tracksError}` : query.trim() ? "Sin resultados para tu búsqueda." : "No hay pistas que coincidan con los filtros."}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
      {#if tracks.length < tracksTotal}
        <div class="load-sentinel" bind:this={tracksSentinel}>
          {tracksLoading ? "Cargando…" : `Mostrando ${tracks.length} de ${tracksTotal}`}
        </div>
      {/if}
      {#if tracksTotal > 0}
        <div class="table-foot">
          {tracks.length} de {tracksTotal} pista{tracksTotal === 1 ? "" : "s"}
        </div>
      {/if}
    </div>
  {:else}
    {#if albums.length === 0 && albumsLoading}
      <div class="load-sentinel">Cargando álbumes…</div>
    {:else if albums.length === 0 && albumsError}
      <div class="empty-state">
        <span class="empty-icon"><Icon name="library" size={22} /></span>
        <h3>Error al cargar la biblioteca</h3>
        <p>{albumsError}</p>
      </div>
    {:else if albums.length === 0}
      <div class="empty-state">
        <span class="empty-icon"><Icon name="library" size={22} /></span>
        <h3>Tu biblioteca está vacía</h3>
        <p>Pulsa <strong>Escanear</strong> arriba para indexar tu colección de música.</p>
      </div>
    {:else}
      <div class="album-grid" data-density={wallDensity}>
        {#each albums as alb (alb.id)}
          <div
            class="album-card"
            role="button"
            tabindex="0"
            aria-label={`${alb.title} — ${alb.album_artist}`}
            onclick={() => openAlbumDetail(alb.id)}
            onkeydown={(e) => e.key === "Enter" && openAlbumDetail(alb.id)}
          >
            <div class="cover-wrap">
              <CoverArt albumId={alb.id} alt={alb.title} size={400} />
              <button
                type="button"
                class="hover-play"
                title="Reproducir álbum"
                aria-label={`Reproducir ${alb.title}`}
                onclick={(e) => {
                  e.stopPropagation();
                  void handlePlayAlbum(alb.id, 0);
                }}
              >
                <Icon name="play" size={15} filled />
              </button>
            </div>
            <div class="card-meta">
              <div class="alb-title" title={alb.title}>{alb.title}</div>
              <div class="alb-sub" title={alb.album_artist}>
                {alb.album_artist} · {alb.year ?? "—"}
              </div>
            </div>
          </div>
        {/each}
      </div>
      {#if albums.length < albumsTotal}
        <div class="load-sentinel" bind:this={albumsSentinel}>
          {albumsLoading ? "Cargando…" : `Mostrando ${albums.length} de ${albumsTotal}`}
        </div>
      {/if}
    {/if}
  {/if}
</div>

{#if selectedAlbum}
  <AlbumDetailPanel
    {selectedAlbum}
    {brokenCovers}
    {coverVersions}
    onCoverBroken={handleCoverBroken}
    onCoverUpdated={markCoverUpdated}
    onClose={() => (selectedAlbum = null)}
    onPlayAlbum={handlePlayAlbum}
    {onOpenInEditor}
  />
{/if}

<style>
  .library-view {
    display: flex;
    flex-direction: column;
    gap: 0.7rem;
  }

  .compact-head {
    display: flex;
    align-items: center;
    gap: 0.85rem;
    flex-wrap: wrap;
    padding-bottom: 0.25rem;
  }

  .head-title-block {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-shrink: 0;
  }

  .compact-head .view-title {
    margin: 0;
    font-size: 1.38rem;
  }

  .count-chip {
    font-family: var(--font-mono);
    font-size: 0.7rem;
    color: var(--text-muted);
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    padding: 0.12rem 0.48rem;
    border-radius: 6px;
  }

  .inline-search {
    flex: 1;
    min-width: 200px;
    max-width: 440px;
  }

  .density-toggle {
    display: inline-flex;
    padding: 2px;
    gap: 1px;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: 8px;
  }

  .density-toggle button {
    background: transparent;
    border: 0;
    color: var(--text-muted);
    font-family: var(--font-mono);
    font-size: 0.68rem;
    font-weight: 700;
    padding: 0.26rem 0.48rem;
    border-radius: 6px;
    min-width: 24px;
  }

  .density-toggle button:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .density-toggle button.active {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
    margin-left: auto;
  }

  .scan-toggle.active {
    border-color: rgba(201, 160, 106, 0.42);
    background: var(--accent-soft);
    color: var(--text-primary);
  }

  .search-wrap {
    position: relative;
    display: flex;
    align-items: center;
  }

  .search-icon {
    position: absolute;
    left: 0.85rem;
    display: inline-flex;
    color: var(--text-muted);
    pointer-events: none;
  }

  .search-wrap input {
    width: 100%;
    padding: 0.46rem 0.85rem 0.46rem 2.2rem;
    font-size: 0.82rem;
    background: var(--bg-surface);
    border-radius: 9px;
  }

  .scan-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 0.6rem;
    align-items: center;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    padding: 0.75rem 0.85rem;
    border-radius: var(--radius-md);
  }

  .scan-bar input {
    flex: 1;
    min-width: 220px;
  }

  .scan-roots {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    width: 100%;
  }

  .scan-input-row {
    display: flex;
    flex: 1;
    min-width: 240px;
    gap: 0.6rem;
    align-items: center;
  }

  .scan-msg {
    font-size: 0.79rem;
    color: var(--ok);
  }

  .scan-progress {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    padding-top: 0.25rem;
  }

  .scan-progress-track {
    width: 100%;
    height: 7px;
    border-radius: 999px;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    overflow: hidden;
  }

  .scan-progress-fill {
    height: 100%;
    border-radius: 999px;
    background: linear-gradient(90deg, #a9855a, var(--accent));
    transition: width 0.22s ease;
  }

  .scan-progress-fill.indeterminate {
    width: 35%;
    animation: scan-indeterminate 1.2s ease-in-out infinite;
  }

  @keyframes scan-indeterminate {
    0% {
      transform: translateX(-100%);
    }
    100% {
      transform: translateX(300%);
    }
  }

  .scan-progress-meta {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.77rem;
    color: var(--text-secondary);
  }

  .scan-progress-meta strong {
    color: var(--text-primary);
    font-weight: 600;
  }

  .pill {
    background: transparent;
    border: 1px solid var(--border-subtle);
    color: var(--text-secondary);
    border-radius: 999px;
    padding: 0.32rem 0.8rem;
    font-size: 0.77rem;
    font-weight: 500;
    white-space: nowrap;
    gap: 0.4rem;
  }

  .pill:hover:not(:disabled) {
    background: var(--bg-elevated);
    border-color: var(--border-strong);
    color: var(--text-primary);
  }

  .pill.active {
    background: var(--accent-soft);
    border-color: rgba(201, 160, 106, 0.45);
    color: var(--text-primary);
  }

  .filters-bar {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .filter-controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }

  .filter-controls select {
    font-size: 0.78rem;
    padding: 0.36rem 1.8rem 0.36rem 0.65rem;
    min-width: 140px;
  }

  .sort-group {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    margin-left: auto;
  }

  .sort-label {
    font-size: 0.64rem;
    font-weight: 700;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .dir-btn {
    padding: 0.3rem 0.5rem;
    font-family: var(--font-mono);
    min-width: 32px;
  }

  .selection-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.6rem;
    flex-wrap: wrap;
    padding: 0.55rem 0.75rem;
    background: var(--accent-soft);
    border: 1px solid rgba(201, 160, 106, 0.3);
    border-radius: var(--radius-md);
    font-size: 0.8rem;
    color: var(--text-primary);
  }

  .selection-actions {
    display: flex;
    gap: 0.4rem;
    flex-wrap: wrap;
    align-items: center;
  }

  .playlist-add {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
  }

  .playlist-add select {
    font-size: 0.72rem;
    padding: 0.28rem 1.6rem 0.28rem 0.5rem;
    min-width: 120px;
  }

  .playlist-msg {
    flex-basis: 100%;
    font-size: 0.74rem;
    color: var(--ok);
  }

  .load-sentinel {
    padding: 0.9rem;
    text-align: center;
    color: var(--text-muted);
    font-size: 0.75rem;
  }

  .table-foot {
    padding: 0.5rem 0.8rem;
    font-size: 0.72rem;
    color: var(--text-muted);
    border-top: 1px solid var(--border-subtle);
  }

  .col-check {
    width: 34px;
    padding-right: 0.2rem;
  }

  .sort-head {
    background: transparent;
    border: 0;
    padding: 0;
    font: inherit;
    font-size: inherit;
    font-weight: inherit;
    letter-spacing: inherit;
    text-transform: inherit;
    color: inherit;
  }

  .sort-head:hover:not(:disabled) {
    background: transparent;
    color: var(--text-primary);
  }

  .link-btn {
    background: transparent;
    border: 0;
    padding: 0;
    font: inherit;
    font-weight: 500;
    color: var(--text-secondary);
    text-align: left;
  }

  .link-btn:hover:not(:disabled) {
    background: transparent;
    color: var(--accent);
    text-decoration: underline;
  }

  .tr-title-line {
    line-height: 1.25;
  }

  .tr-snippet {
    margin-top: 0.14rem;
    font-size: 0.72rem;
    font-weight: 400;
    color: var(--text-muted);
    line-height: 1.35;
  }

  .tr-snippet mark {
    background: rgba(201, 160, 106, 0.24);
    color: var(--text-primary);
    border-radius: 3px;
    padding: 0 2px;
  }

  .table-wrap table {
    min-width: 1040px;
  }

  .fav-cell {
    width: 36px;
    padding-right: 0.2rem;
  }

  .fav-btn {
    display: inline-flex;
    align-items: center;
    background: transparent;
    border: 0;
    padding: 0.25rem;
    color: var(--text-muted);
  }

  .fav-btn:hover:not(:disabled) {
    background: transparent;
    color: var(--accent);
  }

  .fav-btn.active {
    color: var(--accent);
  }

  .rating-cell select {
    font-size: 0.7rem;
    padding: 0.24rem 1.4rem 0.24rem 0.4rem;
    min-width: 74px;
  }

  tbody tr {
    content-visibility: auto;
    contain-intrinsic-size: auto 44px;
  }

  tbody tr.selected {
    background: rgba(201, 160, 106, 0.08);
  }

  .album-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--cover-grid-min, 150px), 1fr));
    gap: 1.15rem 0.9rem;
  }

  .album-grid[data-density="s"] {
    grid-template-columns: repeat(auto-fill, minmax(122px, 1fr));
    gap: 0.85rem 0.65rem;
  }

  .album-grid[data-density="l"] {
    grid-template-columns: repeat(auto-fill, minmax(204px, 1fr));
    gap: 1.45rem 1.2rem;
  }

  .album-card {
    background: transparent;
    border: 0;
    overflow: visible;
    cursor: pointer;
    content-visibility: auto;
    contain-intrinsic-size: auto 210px;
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
    transition: box-shadow 0.22s ease;
  }

  .album-card:hover .cover-wrap {
    box-shadow: 0 14px 32px rgba(0, 0, 0, 0.48);
  }

  .album-card:hover .cover-wrap :global(.sc-cover-img) {
    transform: scale(1.035);
    transition: transform 0.35s ease;
  }

  .hover-play {
    position: absolute;
    right: 0.65rem;
    bottom: 0.65rem;
    width: 40px;
    height: 40px;
    padding: 0;
    border-radius: 50%;
    opacity: 0;
    transform: translateY(6px);
    transition:
      opacity 0.18s ease,
      transform 0.18s ease,
      background 0.18s ease;
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.5);
  }

  .album-card:hover .hover-play,
  .album-card:focus-within .hover-play,
  .hover-play:focus-visible {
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
    margin-top: 0.18rem;
  }
  .table-wrap {
    overflow: auto;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.84rem;
  }

  thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    background: rgba(36, 32, 26, 0.92);
    backdrop-filter: blur(8px);
    text-transform: uppercase;
    font-size: 0.65rem;
    font-weight: 700;
    letter-spacing: 0.1em;
    color: var(--text-muted);
  }

  th,
  td {
    text-align: left;
    padding: 0.62rem 0.8rem;
    border-bottom: 1px solid var(--border-subtle);
  }

  tbody tr {
    transition: background 0.14s ease;
  }

  tbody tr:hover {
    background: rgba(36, 32, 26, 0.55);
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
    gap: 0.35rem;
    justify-content: flex-end;
  }

  .sm {
    padding: 0.3rem 0.6rem;
    font-size: 0.72rem;
  }

  .icon-only {
    padding: 0.3rem 0.45rem;
  }

  .empty {
    color: var(--text-secondary);
    padding: 2.25rem 1rem;
    text-align: center;
  }

  .empty-state {
    grid-column: 1 / -1;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.4rem;
    padding: 3.5rem 1.5rem;
    border: 1px dashed var(--border-strong);
    border-radius: var(--radius-lg);
    background: rgba(27, 23, 18, 0.55);
    text-align: center;
  }

  .empty-icon {
    width: 52px;
    height: 52px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent);
    margin-bottom: 0.4rem;
  }

  .empty-state h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.2rem;
    font-weight: 600;
  }

  .empty-state p {
    margin: 0;
    color: var(--text-secondary);
    font-size: 0.84rem;
  }
</style>
