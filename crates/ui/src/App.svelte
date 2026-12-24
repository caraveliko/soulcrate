<script lang="ts">
  import { onMount } from "svelte";
  import {
    getLibrarySafety,
    getPlayerSnapshot,
    getTrackCoverUrl,
    listLibraryRoots,
    listPendingReviews,
    listPlaylists,
    sendPlayerCommand,
    setLibraryWriteMode,
    subscribeEvents,
  } from "./lib/api";
  import BitacoraView from "./lib/BitacoraView.svelte";
  import ConfirmHost from "./lib/ConfirmHost.svelte";
  import { confirmDialog } from "./lib/confirm";
  import ConverterView from "./lib/ConverterView.svelte";
  import HealthView from "./lib/HealthView.svelte";
  import InspectorPanel from "./lib/library/InspectorPanel.svelte";
  import LibraryView from "./lib/LibraryView.svelte";
  import PersonalView from "./lib/PersonalView.svelte";
  import PlayerBar from "./lib/PlayerBar.svelte";
  import ReviewsView from "./lib/ReviewsView.svelte";
  import SettingsView from "./lib/SettingsView.svelte";
  import SoulseekView from "./lib/SoulseekView.svelte";
  import TagEditor from "./lib/TagEditor.svelte";
  import Icon from "./lib/Icon.svelte";
  import { applySettingsToDocument, settingsStore } from "./lib/stores/settings.svelte";
  import type { LibrarySafetyState, PlayerSnapshot, Playlist } from "./lib/types";

  type Tab =
    | "library"
    | "personal"
    | "tags"
    | "reviews"
    | "soulseek"
    | "converter"
    | "health"
    | "bitacora"
    | "settings";
  type LibraryViewMode = "albums" | "grouped" | "artists" | "tracks" | "genres";

  const savedMode = localStorage.getItem("sc.viewMode");
  const initialMode: LibraryViewMode =
    savedMode === "grouped" ||
    savedMode === "artists" ||
    savedMode === "tracks" ||
    savedMode === "genres"
      ? savedMode
      : settingsStore.value.layout.defaultLibraryView;

  let activeTab = $state<Tab>("library");
  let libraryMode = $state<LibraryViewMode>(initialMode);
  let toolsOpen = $state(localStorage.getItem("sc.toolsOpen") !== "0");
  let playlists = $state<Playlist[]>([]);
  let editorPaths = $state<string[]>([]);
  let pendingReviewCount = $state(0);
  let showInspector = $state(
    localStorage.getItem("sc.showInspector") === "1" ||
      settingsStore.value.layout.inspectorDefaultOpen,
  );
  let nowPlayingCoverBroken = $state(false);
  let lastTrackId = $state<string | null>(null);

  const layoutPrefs = $derived(settingsStore.value.layout);

  $effect(() => {
    applySettingsToDocument(settingsStore.value);
    if (settingsStore.value.layout.titleShowsSection) {
      const names: Record<Tab, string> = {
        library: "Biblioteca",
        personal: "Playlists",
        tags: "Editor de Tags",
        reviews: "Revisión Discogs",
        soulseek: "Soulseek P2P",
        converter: "Conversor",
        health: "Salud",
        bitacora: "Bitácora",
        settings: "Opciones",
      };
      document.title = `SoulCrate — ${names[activeTab]}`;
    } else {
      document.title = "SoulCrate";
    }
  });

  function openLibraryMode(mode: LibraryViewMode) {
    libraryMode = mode;
    localStorage.setItem("sc.viewMode", mode);
    activeTab = "library";
  }

  function toggleTools() {
    toolsOpen = !toolsOpen;
    localStorage.setItem("sc.toolsOpen", toolsOpen ? "1" : "0");
  }

  async function refreshPlaylists() {
    try {
      playlists = await listPlaylists();
    } catch {
      // Optional sidebar section
    }
  }

  function toggleInspector() {
    showInspector = !showInspector;
    localStorage.setItem("sc.showInspector", showInspector ? "1" : "0");
  }

  function matchesShortcut(e: KeyboardEvent, combo: string | undefined): boolean {
    if (!combo) return false;
    const parts = combo.split("+").map((p) => p.trim().toLowerCase());
    const keyPart = parts.pop();
    if (!keyPart) return false;
    const needCtrl = parts.includes("ctrl") || parts.includes("cmd");
    const needAlt = parts.includes("alt");
    const needShift = parts.includes("shift");
    if (Boolean(e.ctrlKey || e.metaKey) !== needCtrl) return false;
    if (Boolean(e.altKey) !== needAlt) return false;
    if (Boolean(e.shiftKey) !== needShift) return false;
    if (keyPart === "space") return e.code === "Space" || e.key === " ";
    return e.key.toLowerCase() === keyPart;
  }

  function handleGlobalKeydown(e: KeyboardEvent) {
    const target = e.target as HTMLElement | null;
    const isTyping =
      target &&
      (target.tagName === "INPUT" ||
        target.tagName === "TEXTAREA" ||
        target.tagName === "SELECT" ||
        target.isContentEditable);

    const sc = settingsStore.value.shortcuts;

    if (
      matchesShortcut(e, sc.openOptions) ||
      ((e.ctrlKey || e.metaKey) && e.key === ",")
    ) {
      e.preventDefault();
      activeTab = "settings";
      return;
    }

    if (matchesShortcut(e, sc.toggleInspector) && !isTyping) {
      e.preventDefault();
      toggleInspector();
      return;
    }

    if (matchesShortcut(e, sc.searchLibrary)) {
      if (activeTab === "library") {
        const search = document.querySelector<HTMLInputElement>(
          '.library-view input[type="search"]',
        );
        if (search) {
          e.preventDefault();
          search.focus();
          search.select();
        }
      } else if (activeTab === "settings") {
        const search = document.querySelector<HTMLInputElement>(
          '.settings-view input[type="search"]',
        );
        if (search) {
          e.preventDefault();
          search.focus();
          search.select();
        }
      }
      return;
    }

    if (matchesShortcut(e, sc.togglePlay) && !isTyping) {
      if (snapshot.current_track) {
        e.preventDefault();
        const action = snapshot.state === "playing" ? "pause" : "play";
        void sendPlayerCommand({ action }).then(refreshSnapshot);
      }
    }
  }
  let snapshot = $state<PlayerSnapshot>({
    state: "stopped",
    current_track: null,
    queue_index: 0,
    queue_len: 0,
    position_ms: 0,
    duration_ms: 0,
    volume: 1.0,
    muted: false,
    replay_gain_mode: "off",
  });
  let safety = $state<LibrarySafetyState | null>(null);
  let openRoots = $state(0);
  let bitacoraHighlight = $state("");
  let busy = $state(false);

  const armed = $derived(safety?.write_mode === "approval_required");

  async function refreshSnapshot() {
    snapshot = await getPlayerSnapshot();
    const tid = snapshot.current_track?.track_id ?? null;
    if (tid !== lastTrackId) {
      lastTrackId = tid;
      nowPlayingCoverBroken = false;
    }
  }

  async function refreshSafety() {
    try {
      safety = await getLibrarySafety();
      const roots = await listLibraryRoots();
      openRoots = roots.filter((r) => r.write_enabled).length;
    } catch {
      // Safety state is optional for navigation.
    }
  }

  async function toggleWriteMode() {
    if (!safety) return;
    const next = safety.write_mode === "approval_required" ? "read_only" : "approval_required";
    if (next === "approval_required") {
      const confirmed = await confirmDialog({
        title: "Desbloquear escritura de la biblioteca",
        message:
          "Cada cambio seguirá requiriendo vista previa, plan inmutable y confirmación explícita, con copia de seguridad y undo persistente.",
        details: [
          "Solo se podrá escribir dentro de las raíces con permiso de escritura activado en Salud → Seguridad.",
          "Puedes volver a bloquear la escritura en cualquier momento.",
          `Raíces con permiso de escritura abierto ahora: ${openRoots}.`,
        ],
        confirmLabel: "Desbloquear",
      });
      if (!confirmed) return;
    }
    busy = true;
    try {
      safety = await setLibraryWriteMode(next);
    } finally {
      busy = false;
    }
  }

  async function refreshReviewCount() {
    const items = await listPendingReviews();
    pendingReviewCount = items.length;
  }

  onMount(() => {
    let cleanup = () => {};
    void refreshSnapshot();
    void refreshReviewCount();
    void refreshSafety();
    void refreshPlaylists();
    void settingsStore.hydrateFromBackend();
    void subscribeEvents((ev) => {
      if (ev.type === "PlaybackStateChanged" || ev.type === "VolumeChanged") {
        void refreshSnapshot();
      }
      if (ev.type === "ReviewRequired" || ev.type === "AlbumAdded") {
        void refreshReviewCount();
      }
    }).then((fn) => {
      cleanup = fn;
    });
    window.addEventListener("keydown", handleGlobalKeydown);
    return () => {
      cleanup();
      window.removeEventListener("keydown", handleGlobalKeydown);
    };
  });

  function openInEditor(paths: string[]) {
    editorPaths = paths;
    activeTab = "tags";
  }
</script>

<div class="shell" class:with-inspector={showInspector}>
  <aside class="sidebar">
    <div class="brand">
      <div class="logo-mark" aria-hidden="true">
        <span class="logo-groove"></span>
        <span class="logo-core"></span>
      </div>
      <div class="brand-text">
        <h1>SoulCrate</h1>
        <span class="ver">Studio &amp; Tag Engine</span>
      </div>
    </div>

    <div class="safety-key-wrap">
      <button
        type="button"
        class="safety-lock"
        class:armed={armed}
        class:busy={busy}
        disabled={busy || !safety}
        title={armed ? "Bloquear la escritura (inmediato)" : "Permitir escritura con aprobación"}
        aria-label={armed ? "Escritura armada: bloquear" : "Escritura bloqueada: armar con confirmación"}
        onclick={() => void toggleWriteMode()}
      >
        <span class="safety-lock-icon"><Icon name={armed ? "unlock" : "lock"} size={14} /></span>
        <span class="safety-lock-copy">
          <span class="safety-lock-label">{armed ? "Escritura activa" : "Solo lectura"}</span>
          <span class="safety-lock-hint">
            {armed ? `${openRoots} raíz(es) abierta(s)` : "Toca para armar con confirmación"}
          </span>
        </span>
      </button>
      {#if armed && openRoots === 0}
        <button type="button" class="safety-key-link" onclick={() => (activeTab = "health")}>
          Ninguna raíz abierta: revisar permisos en Salud
        </button>
      {/if}
    </div>

    <nav class="sidebar-nav" aria-label="Navegación principal">
      <p class="nav-label">Biblioteca</p>
      <button
        class:active={activeTab === "library" && libraryMode === "albums"}
        onclick={() => openLibraryMode("albums")}
      >
        <Icon name="disc" size={16} />
        <span>Álbumes</span>
      </button>
      <button
        class:active={activeTab === "library" && libraryMode === "grouped"}
        onclick={() => openLibraryMode("grouped")}
      >
        <Icon name="list" size={16} />
        <span>Agrupada</span>
      </button>
      <button
        class:active={activeTab === "library" && libraryMode === "tracks"}
        onclick={() => openLibraryMode("tracks")}
      >
        <Icon name="library" size={16} />
        <span>Pistas</span>
      </button>
      <button
        class:active={activeTab === "library" && libraryMode === "artists"}
        onclick={() => openLibraryMode("artists")}
      >
        <Icon name="users" size={16} />
        <span>Artistas</span>
      </button>
      <button
        class:active={activeTab === "library" && libraryMode === "genres"}
        onclick={() => openLibraryMode("genres")}
      >
        <Icon name="flag" size={16} />
        <span>Géneros</span>
      </button>

      {#if layoutPrefs.showPlaylistsSection}
      <div class="nav-section-head">
        <p class="nav-label">Playlists</p>
        <button
          type="button"
          class="mini-icon-btn"
          title="Gestionar playlists"
          aria-label="Gestionar playlists"
          onclick={() => (activeTab = "personal")}
        >
          <Icon name="plus" size={13} />
        </button>
      </div>
      {#if playlists.length > 0}
        <div class="sidebar-playlists">
          {#each playlists.slice(0, 6) as pl (pl.id)}
            <button
              class="pl-item"
              class:active={activeTab === "personal"}
              onclick={() => (activeTab = "personal")}
              title={pl.name}
            >
              <span class="pl-name">{pl.name}</span>
              <span class="pl-count mono">{pl.track_count}</span>
            </button>
          {/each}
        </div>
      {:else}
        <button
          class="pl-empty-btn"
          class:active={activeTab === "personal"}
          onclick={() => (activeTab = "personal")}
        >
          <Icon name="heart" size={14} />
          <span>Mi biblioteca</span>
        </button>
      {/if}
      {/if}

      {#if layoutPrefs.showSoulseekNav}
      <p class="nav-label">Descubrimiento &amp; P2P</p>
      <button class:active={activeTab === "soulseek"} onclick={() => (activeTab = "soulseek")}>
        <Icon name="transfer" size={16} />
        <span>Soulseek P2P</span>
      </button>
      {/if}

      {#if layoutPrefs.showToolsSection}
      <button
        type="button"
        class="nav-accordion"
        aria-expanded={toolsOpen}
        onclick={toggleTools}
      >
        <span class="nav-label">Herramientas</span>
        {#if !toolsOpen && pendingReviewCount > 0}
          <span class="nav-badge">{pendingReviewCount}</span>
        {/if}
        <span class="acc-chev">
          <Icon name={toolsOpen ? "chevron-down" : "chevron-right"} size={13} />
        </span>
      </button>
      {#if toolsOpen}
        <button class:active={activeTab === "tags"} onclick={() => (activeTab = "tags")}>
          <Icon name="tag" size={15} />
          <span>Editor de Tags</span>
        </button>
        {#if layoutPrefs.showReviewsNav}
        <button class:active={activeTab === "reviews"} onclick={() => (activeTab = "reviews")}>
          <Icon name="disc" size={15} />
          <span>Revisión Discogs</span>
          {#if pendingReviewCount > 0}
            <span class="nav-badge">{pendingReviewCount}</span>
          {/if}
        </button>
        {/if}
        {#if layoutPrefs.showConverterNav}
        <button class:active={activeTab === "converter"} onclick={() => (activeTab = "converter")}>
          <Icon name="sliders" size={15} />
          <span>Conversor</span>
        </button>
        {/if}
        {#if layoutPrefs.showHealthNav}
        <button class:active={activeTab === "health"} onclick={() => (activeTab = "health")}>
          <Icon name="shield" size={15} />
          <span>Salud</span>
        </button>
        <button
          class:active={activeTab === "bitacora"}
          onclick={() => {
            bitacoraHighlight = "";
            activeTab = "bitacora";
          }}
        >
          <Icon name="book" size={15} />
          <span>Bitácora</span>
        </button>
        {/if}
      {/if}
      {/if}

      <button
        class:active={activeTab === "settings"}
        onclick={() => (activeTab = "settings")}
        title="Opciones y Apariencia (Ctrl+O)"
      >
        <Icon name="settings" size={15} />
        <span>Opciones</span>
      </button>
    </nav>

    <div class="sidebar-bottom">
      {#if snapshot.current_track && layoutPrefs.showNowPlayingArtInSidebar}
        <div class="now-playing-art" title={`${snapshot.current_track.title} — ${snapshot.current_track.artist}`}>
          {#if !nowPlayingCoverBroken}
            <img
              src={getTrackCoverUrl(snapshot.current_track.track_id, 400)}
              alt={snapshot.current_track.album}
              onerror={() => (nowPlayingCoverBroken = true)}
            />
          {:else}
            <div class="now-playing-fallback" aria-hidden="true">
              <div class="mini-vinyl"></div>
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </aside>

  <main class="content">
    {#if activeTab === "library"}
      <LibraryView
        viewMode={libraryMode}
        onChangeViewMode={openLibraryMode}
        onOpenInEditor={openInEditor}
        onPlaybackStarted={refreshSnapshot}
      />
    {:else if activeTab === "personal"}
      <PersonalView />
    {:else if activeTab === "tags"}
      <TagEditor initialPaths={editorPaths} />
    {:else if activeTab === "reviews"}
      <ReviewsView />
    {:else if activeTab === "soulseek"}
      <SoulseekView />
    {:else if activeTab === "health"}
      <HealthView
        onOpenPlan={(id) => {
          bitacoraHighlight = id;
          activeTab = "bitacora";
        }}
      />
    {:else if activeTab === "bitacora"}
      <BitacoraView
        highlightPlanId={bitacoraHighlight}
        onNavigateSafety={() => (activeTab = "health")}
      />
    {:else if activeTab === "settings"}
      <SettingsView />
    {:else}
      <ConverterView />
    {/if}
  </main>

  {#if showInspector}
    <InspectorPanel
      {snapshot}
      onClose={toggleInspector}
      onOpenInEditor={openInEditor}
    />
  {/if}

  <PlayerBar
    {snapshot}
    inspectorOpen={showInspector}
    onToggleInspector={toggleInspector}
    onRefresh={refreshSnapshot}
  />
</div>

<ConfirmHost />

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--sidebar-width, 216px) 1fr;
    grid-template-rows: 1fr var(--player-bar-height, 76px);
    height: 100vh;
    background: transparent;
  }

  .shell.with-inspector {
    grid-template-columns: var(--sidebar-width, 216px) 1fr 272px;
  }

  .sidebar {
    background: var(--sidebar-bg, linear-gradient(180deg, #171310 0%, #110e0c 100%));
    padding: 1rem 0.7rem 0.7rem;
    display: flex;
    flex-direction: column;
    gap: 1.15rem;
    border-right: 1px solid var(--border-subtle);
    min-height: 0;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0 0.4rem;
  }

  .logo-mark {
    position: relative;
    width: 38px;
    height: 38px;
    border-radius: 12px;
    flex-shrink: 0;
    background: radial-gradient(circle at 32% 28%, #ecd0a6 0%, #c9a06a 46%, #8a6a42 100%);
    box-shadow:
      inset 0 0 0 1px rgba(255, 255, 255, 0.14),
      0 6px 16px rgba(0, 0, 0, 0.35);
  }

  .logo-groove {
    position: absolute;
    inset: 6px;
    border-radius: 50%;
    border: 1px solid rgba(28, 20, 9, 0.45);
  }

  .logo-core {
    position: absolute;
    top: 50%;
    left: 50%;
    width: 8px;
    height: 8px;
    transform: translate(-50%, -50%);
    border-radius: 50%;
    background: #1c1409;
    box-shadow: 0 0 0 2px rgba(236, 208, 166, 0.5);
  }

  .brand-text {
    min-width: 0;
  }

  .brand h1 {
    font-family: var(--font-display);
    font-size: 1.18rem;
    font-weight: 600;
    letter-spacing: 0.015em;
    margin: 0;
    line-height: 1.1;
  }

  .ver {
    display: block;
    margin-top: 0.18rem;
    font-size: 0.6rem;
    font-weight: 600;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  nav {
    display: flex;
    flex-direction: column;
    gap: 0.22rem;
  }

  .sidebar-nav {
    display: flex;
    flex-direction: column;
    gap: 0.18rem;
    overflow-y: auto;
    min-height: 0;
  }

  .nav-label {
    margin: 0 0 0.25rem;
    padding-left: 0.55rem;
    font-size: 0.58rem;
    font-weight: 700;
    letter-spacing: 0.16em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .nav-section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: 0.78rem;
    padding-right: 0.25rem;
  }

  .nav-section-head .nav-label {
    margin: 0;
  }

  .mini-icon-btn {
    width: 22px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-muted);
    display: grid;
    place-items: center;
  }

  .mini-icon-btn:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .sidebar-playlists {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  nav button.pl-item {
    padding: 0.36rem 0.6rem;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  .pl-name {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .pl-count {
    margin-left: auto;
    font-size: 0.68rem;
    color: var(--text-muted);
  }

  nav button.pl-empty-btn {
    padding: 0.38rem 0.6rem;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  nav button.nav-accordion {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    margin-top: 0.78rem;
    padding: 0.32rem 0.35rem 0.28rem 0.55rem;
    border-radius: 7px;
  }

  nav button.nav-accordion .nav-label {
    margin: 0;
    padding: 0;
  }

  .acc-chev {
    margin-left: auto;
    display: inline-flex;
    color: var(--text-muted);
  }

  nav button {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 0.6rem;
    width: 100%;
    text-align: left;
    background: transparent;
    border: 0;
    color: var(--text-secondary);
    padding: 0.48rem 0.65rem;
    border-radius: 8px;
    font-size: 0.82rem;
    font-weight: 500;
    letter-spacing: 0;
    transition:
      background 0.14s ease,
      color 0.14s ease,
      box-shadow 0.14s ease;
  }

  nav button :global(svg) {
    color: var(--text-muted);
    transition: color 0.16s ease;
  }

  nav button:hover {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  nav button:hover :global(svg) {
    color: var(--text-secondary);
  }

  nav button.active {
    background: linear-gradient(90deg, var(--accent-soft), rgba(201, 160, 106, 0.03));
    color: var(--text-primary);
    box-shadow: inset 2px 0 0 var(--accent);
  }

  nav button.active :global(svg) {
    color: var(--accent);
  }

  .nav-badge {
    margin-left: auto;
    background: var(--accent);
    color: var(--accent-contrast);
    border-radius: 999px;
    padding: 0.05rem 0.42rem;
    font-size: 0.68rem;
    font-weight: 700;
    min-width: 19px;
    text-align: center;
  }

  .sidebar-bottom {
    margin-top: auto;
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
  }

  .safety-lock {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    width: 100%;
    padding: 0.4rem 0.6rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: 8px;
    color: var(--text-secondary);
    font-size: 0.72rem;
    font-weight: 500;
    transition:
      background 0.2s ease,
      border-color 0.2s ease,
      color 0.2s ease;
  }

  .safety-lock:hover:not(:disabled) {
    background: var(--bg-elevated);
    border-color: var(--border-strong);
    color: var(--text-primary);
  }

  .safety-lock.armed {
    border-color: rgba(201, 160, 106, 0.55);
    background: var(--accent-soft);
    color: var(--accent-hover);
  }

  .safety-lock.busy {
    opacity: 0.6;
  }

  .safety-key-wrap {
    padding: 0.6rem 0.4rem;
    border-bottom: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .safety-key-link {
    background: none;
    border: none;
    padding: 0;
    color: var(--warn);
    font-size: 0.72rem;
    text-align: left;
    cursor: pointer;
    text-decoration: underline;
  }

  .safety-lock-icon {
    display: inline-flex;
    color: inherit;
  }

  .safety-lock-copy {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    min-width: 0;
    text-align: left;
  }

  .safety-lock-label {
    font-weight: 600;
  }

  .safety-lock-hint {
    font-size: 0.64rem;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .now-playing-art {
    width: 100%;
    aspect-ratio: 1 / 1;
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    box-shadow: 0 10px 24px rgba(0, 0, 0, 0.45);
  }

  .now-playing-art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .now-playing-fallback {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    background: radial-gradient(circle at 30% 25%, #2d251d, #14110d);
  }

  .mini-vinyl {
    width: 58%;
    height: 58%;
    border-radius: 50%;
    background: radial-gradient(
      circle,
      #c9a06a 0 12%,
      #1b1712 13% 24%,
      rgba(255, 255, 255, 0.08) 25% 26.5%,
      #120f0c 27% 100%
    );
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5);
  }

  .content {
    padding: 0.9rem 1.2rem 1.25rem;
    overflow: auto;
    min-width: 0;
    min-height: 0;
  }
</style>
