<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import SoulseekRoomsPanel from "./soulseek/SoulseekRoomsPanel.svelte";
  import SoulseekSearchPanel from "./soulseek/SoulseekSearchPanel.svelte";
  import SoulseekSocialPanel from "./soulseek/SoulseekSocialPanel.svelte";
  import SoulseekTransfersPanel from "./soulseek/SoulseekTransfersPanel.svelte";
  import { type UploadItem } from "./soulseek/format";
  import {
    listDownloads,
    soulseekAddContact,
    soulseekAntiLeecherStatus,
    soulseekBrowseUser,
    soulseekCancelDownload,
    soulseekCancelUpload,
    soulseekChatHistory,
    soulseekConnect,
    soulseekDisconnect,
    soulseekEnqueueAlbum,
    soulseekJoinRoom,
    soulseekLeaveRoom,
    soulseekListContacts,
    soulseekListRooms,
    soulseekListUploads,
    soulseekProcessStagedDownloads,
    soulseekRefreshContact,
    soulseekRefreshRoomDirectory,
    soulseekRemoveContact,
    soulseekRoomDirectory,
    soulseekRoomHistory,
    soulseekRoomSearch,
    soulseekSearch,
    soulseekSearchResults,
    soulseekSendChat,
    soulseekSendRoomMessage,
    soulseekSetAway,
    soulseekSetUploadLimit,
    soulseekStatus,
    soulseekUpdateAntiLeecher,
    soulseekUpdateShares,
    subscribeEvents,
  } from "./api";
  import type {
    AlbumSearchGroup,
    AntiLeecherSettings,
    AntiLeecherStatus,
    DownloadRecord,
    SoulseekChatMessage,
    SoulseekContact,
    SoulseekFileEntry,
    SoulseekRoom,
    SoulseekRoomMessage,
    SoulseekRoomSummary,
    SoulseekStatus,
  } from "./types";

  let serverAddr = $state("server.slsknet.org:2242");
  let username = $state("");
  let password = $state("");
  let listenPort = $state(2234);

  let status = $state<SoulseekStatus>({
    connected: false,
    listen_port: null,
    upload_limit_bps: null,
    shared_dirs: [],
    away: false,
  });
  let connecting = $state(false);
  let errorMsg = $state<string | null>(null);
  let infoMsg = $state<string | null>(null);

  let showShares = $state(false);
  let sharesInput = $state("");
  let sharesTouched = $state(false);
  let indexingShares = $state(false);
  let indexedCount = $state<number | null>(null);

  let antiLeecher = $state<AntiLeecherStatus | null>(null);
  let antiEnabled = $state(true);
  let antiMinFiles = $state(1);
  let antiMinFolders = $state(0);
  let antiMinMb = $state(0);
  let antiAllowlist = $state("");
  let antiBlocklist = $state("");
  let savingAnti = $state(false);

  let browseUser = $state<string | null>(null);
  let browseFiles = $state<SoulseekFileEntry[]>([]);
  let browsing = $state(false);
  let browseEnqueuing = $state<string | null>(null);

  let roomSearchQuery = $state("");
  let roomSearching = $state(false);
  let unreadPeers = $state<Record<string, number>>({});
  let unreadRooms = $state<Record<string, number>>({});

  let searchQuery = $state("");
  let searching = $state(false);
  let activeSearchId = $state<string | null>(null);
  let searchResults = $state<AlbumSearchGroup[]>([]);
  let enqueuingKey = $state<string | null>(null);

  let downloads = $state<DownloadRecord[]>([]);
  let loadingDownloads = $state(false);

  let contacts = $state<SoulseekContact[]>([]);
  let newContact = $state("");
  let addingContact = $state(false);
  let away = $state(false);

  let chatPeer = $state<string | null>(null);
  let chatInput = $state("");
  let chatMessages = $state<SoulseekChatMessage[]>([]);
  let sendingChat = $state(false);

  let uploads = $state<Record<string, UploadItem>>({});
  let uploadLimitInput = $state("");
  let uploadLimitTouched = $state(false);

  let rooms = $state<SoulseekRoom[]>([]);
  let roomDirectory = $state<SoulseekRoomSummary[]>([]);
  let newRoom = $state("");
  let joiningRoom = $state(false);
  let activeRoom = $state<string | null>(null);
  let roomInput = $state("");
  let roomMessages = $state<SoulseekRoomMessage[]>([]);
  let sendingRoom = $state(false);

  let searchPollTimer: ReturnType<typeof setInterval> | null = null;
  let downloadsPollTimer: ReturnType<typeof setInterval> | null = null;
  let unlistenEvents: (() => void) | null = null;

  const uploadList = $derived(Object.values(uploads));

  function stopSearchPolling() {
    if (searchPollTimer !== null) {
      clearInterval(searchPollTimer);
      searchPollTimer = null;
    }
  }

  async function refreshStatus() {
    try {
      status = await soulseekStatus();
      away = status.away;
      if (!sharesTouched && status.shared_dirs.length > 0) {
        sharesInput = status.shared_dirs.join("\n");
      }
      if (!uploadLimitTouched) {
        uploadLimitInput = status.upload_limit_bps
          ? String(Math.round(status.upload_limit_bps / 1024))
          : "";
      }
    } catch {
      // ignore transient status errors
    }
  }

  function syncAntiFields(settings: AntiLeecherSettings) {
    antiEnabled = settings.enabled;
    antiMinFiles = settings.min_shared_files;
    antiMinFolders = settings.min_shared_folders;
    antiMinMb = Math.round(settings.min_shared_bytes / (1024 * 1024));
    antiAllowlist = settings.allowlist.join(", ");
    antiBlocklist = settings.blocklist.join(", ");
  }

  async function refreshAntiLeecher() {
    try {
      const current = await soulseekAntiLeecherStatus();
      antiLeecher = current;
      syncAntiFields(current.settings);
    } catch {
      // ignore transient anti-leecher errors
    }
  }

  async function handleSaveAntiLeecher() {
    errorMsg = null;
    infoMsg = null;
    savingAnti = true;
    try {
      const split = (text: string) =>
        text
          .split(/[\n,]+/)
          .map((item) => item.trim())
          .filter((item) => item.length > 0);
      const settings: AntiLeecherSettings = {
        enabled: antiEnabled,
        min_shared_files: Math.max(0, Math.floor(Number(antiMinFiles) || 0)),
        min_shared_folders: Math.max(0, Math.floor(Number(antiMinFolders) || 0)),
        min_shared_bytes: Math.max(0, Math.round((Number(antiMinMb) || 0) * 1024 * 1024)),
        cache_ttl_secs: antiLeecher?.settings.cache_ttl_secs ?? 43200,
        verify_timeout_secs: antiLeecher?.settings.verify_timeout_secs ?? 6,
        allowlist: split(antiAllowlist),
        blocklist: split(antiBlocklist),
      };
      const updated = await soulseekUpdateAntiLeecher(settings);
      antiLeecher = updated;
      syncAntiFields(updated.settings);
      infoMsg = "Configuración anti-leecher guardada.";
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      savingAnti = false;
    }
  }

  async function handleBrowseUser(user: string) {
    errorMsg = null;
    infoMsg = null;
    browseUser = user;
    browseFiles = [];
    browsing = true;
    try {
      const tree = await soulseekBrowseUser(user);
      browseFiles = tree.files;
      if (tree.files.length === 0) {
        infoMsg = `@${user} no expone archivos compartidos.`;
      }
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      browsing = false;
    }
  }

  async function handleDownloadBrowseFile(file: SoulseekFileEntry) {
    const user = browseUser;
    if (!user) return;
    errorMsg = null;
    infoMsg = null;
    browseEnqueuing = file.path;
    try {
      const ids = await soulseekEnqueueAlbum(user, [file.path], null);
      const name = file.path.split("/").pop()?.split("\\").pop() ?? file.path;
      infoMsg = `Encolado ${name} desde @${user} (${ids.length}).`;
      await refreshDownloads();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      browseEnqueuing = null;
    }
  }

  async function handleRoomSearch() {
    const room = activeRoom;
    const query = roomSearchQuery.trim();
    if (!room || !query) return;
    errorMsg = null;
    infoMsg = null;
    roomSearching = true;
    stopSearchPolling();
    try {
      const id = await soulseekRoomSearch(room, query);
      activeSearchId = id;
      searchResults = await soulseekSearchResults(id);
      infoMsg = `Buscando "${query}" en #${room}...`;
      let ticks = 0;
      searchPollTimer = setInterval(async () => {
        ticks += 1;
        if (!activeSearchId || ticks > 12) {
          stopSearchPolling();
          roomSearching = false;
          return;
        }
        try {
          searchResults = await soulseekSearchResults(activeSearchId);
        } catch {
          // keep polling
        }
      }, 1000);
      roomSearchQuery = "";
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
      roomSearching = false;
    }
  }

  async function refreshDownloads() {
    loadingDownloads = true;
    try {
      downloads = await listDownloads();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      loadingDownloads = false;
    }
  }

  async function refreshContacts() {
    try {
      contacts = await soulseekListContacts();
    } catch {
      // ignore transient errors when the daemon is not reachable
    }
  }

  async function refreshUploads() {
    try {
      const rows = await soulseekListUploads(100);
      const next: Record<string, UploadItem> = {};
      for (const row of rows) {
        const key = `${row.username}::${row.remote_path}`;
        const live = uploads[key];
        const liveActive =
          live !== undefined && ["queued", "requesting", "uploading"].includes(live.status);
        next[key] = {
          key,
          id: row.id,
          username: row.username,
          path: row.remote_path,
          uploaded: liveActive ? Math.max(live.uploaded, row.uploaded_bytes) : row.uploaded_bytes,
          total: row.total_bytes || (live?.total ?? 0),
          speed: liveActive ? live.speed : 0,
          status: liveActive ? live.status : row.status,
          error: row.error_message,
        };
      }
      for (const [key, live] of Object.entries(uploads)) {
        if (!next[key] && ["queued", "requesting", "uploading"].includes(live.status)) {
          next[key] = live;
        }
      }
      uploads = next;
    } catch {
      // ignore transient history errors
    }
  }

  async function handleCancelUpload(item: UploadItem) {
    errorMsg = null;
    try {
      const cancelled = await soulseekCancelUpload(item.username, item.path);
      if (!cancelled) {
        infoMsg = "La subida ya no estaba activa.";
      }
      await refreshUploads();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function handleApplyUploadLimit() {
    errorMsg = null;
    uploadLimitTouched = true;
    const parsed = Number.parseInt(uploadLimitInput.trim(), 10);
    try {
      const limitBps = Number.isFinite(parsed) && parsed > 0 ? parsed * 1024 : null;
      await soulseekSetUploadLimit(limitBps);
      await refreshStatus();
      infoMsg = limitBps ? `Límite de subida: ${parsed} KB/s` : "Subida sin límite de velocidad.";
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function refreshRooms() {
    try {
      rooms = await soulseekListRooms();
    } catch {
      // ignore transient room errors
    }
  }

  async function refreshRoomDirectory() {
    try {
      roomDirectory = await soulseekRoomDirectory();
    } catch {
      // ignore transient directory errors
    }
  }

  async function handleJoinRoom(roomName?: string) {
    const name = (roomName ?? newRoom).trim();
    if (!name) return;
    errorMsg = null;
    infoMsg = null;
    joiningRoom = true;
    try {
      await soulseekJoinRoom(name);
      if (roomName === undefined) newRoom = "";
      await refreshRooms();
      infoMsg = `Entrando en la sala ${name}...`;
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      joiningRoom = false;
    }
  }

  async function handleLeaveRoom(room: string) {
    errorMsg = null;
    try {
      await soulseekLeaveRoom(room);
      if (activeRoom === room) {
        activeRoom = null;
        roomMessages = [];
      }
      await refreshRooms();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function handleRefreshRoomDirectory() {
    errorMsg = null;
    try {
      await soulseekRefreshRoomDirectory();
      infoMsg = "Solicitando directorio de salas...";
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function loadRoomChat(room: string) {
    try {
      roomMessages = await soulseekRoomHistory(room, 200);
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function openRoomChat(room: string) {
    errorMsg = null;
    activeRoom = room;
    roomInput = "";
    unreadRooms = { ...unreadRooms, [room.toLowerCase()]: 0 };
    await loadRoomChat(room);
  }

  async function handleSendRoomMessage() {
    const text = roomInput.trim();
    const room = activeRoom;
    if (!room || !text) return;
    errorMsg = null;
    sendingRoom = true;
    try {
      await soulseekSendRoomMessage(room, text);
      roomInput = "";
      await loadRoomChat(room);
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      sendingRoom = false;
    }
  }

  async function handleAddContact() {
    const name = newContact.trim();
    if (!name) return;
    errorMsg = null;
    infoMsg = null;
    addingContact = true;
    try {
      await soulseekAddContact(name);
      newContact = "";
      await refreshContacts();
      infoMsg = `Usuario ${name} añadido a la lista.`;
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      addingContact = false;
    }
  }

  async function handleRemoveContact(username: string) {
    errorMsg = null;
    try {
      await soulseekRemoveContact(username);
      if (chatPeer && chatPeer.toLowerCase() === username.toLowerCase()) {
        chatPeer = null;
        chatMessages = [];
      }
      await refreshContacts();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function handleRefreshContact(username: string) {
    errorMsg = null;
    try {
      await soulseekRefreshContact(username);
      await refreshContacts();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function handleToggleAway() {
    errorMsg = null;
    try {
      await soulseekSetAway(!away);
      away = !away;
      infoMsg = away ? "Modo ausente activado." : "De vuelta en línea.";
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function loadChat(username: string) {
    try {
      chatMessages = await soulseekChatHistory(username, 200);
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function openChat(username: string) {
    errorMsg = null;
    chatPeer = username;
    chatInput = "";
    unreadPeers = { ...unreadPeers, [username.toLowerCase()]: 0 };
    await loadChat(username);
  }

  async function handleSendChat() {
    const text = chatInput.trim();
    const peer = chatPeer;
    if (!peer || !text) return;
    errorMsg = null;
    sendingChat = true;
    try {
      await soulseekSendChat(peer, text);
      chatInput = "";
      await loadChat(peer);
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      sendingChat = false;
    }
  }

  function handleEvent(ev: {
    type: string;
    payload: Record<string, unknown>;
  }) {
    if (ev.type === "SoulseekPrivateMessage") {
      const p = ev.payload as {
        username?: string;
        message?: string;
        timestamp?: number;
        from_self?: boolean;
      };
      if (p.username && chatPeer && p.username.toLowerCase() === chatPeer.toLowerCase()) {
        void loadChat(chatPeer);
      } else if (p.username && !p.from_self) {
        const key = p.username.toLowerCase();
        unreadPeers = { ...unreadPeers, [key]: (unreadPeers[key] ?? 0) + 1 };
      }
    } else if (ev.type === "SoulseekUserStatusChanged") {
      void refreshContacts();
    } else if (ev.type === "SoulseekUploadProgress") {
      const p = ev.payload as {
        username?: string;
        remote_path?: string;
        uploaded_bytes?: number;
        total_bytes?: number;
        speed_bps?: number;
      };
      if (!p.username || !p.remote_path) return;
      const key = `${p.username}::${p.remote_path}`;
      const prev = uploads[key];
      uploads = {
        ...uploads,
        [key]: {
          key,
          username: p.username,
          path: p.remote_path,
          uploaded: p.uploaded_bytes ?? 0,
          total: p.total_bytes ?? 0,
          speed: p.speed_bps ?? 0,
          status: "uploading",
          error: prev?.error ?? null,
        },
      };
    } else if (ev.type === "SoulseekUploadStateChanged") {
      const p = ev.payload as {
        username?: string;
        remote_path?: string;
        status?: string;
        error?: string | null;
      };
      if (!p.username || !p.remote_path) return;
      const key = `${p.username}::${p.remote_path}`;
      const prev = uploads[key];
      const status = p.status ?? "unknown";
      uploads = {
        ...uploads,
        [key]: {
          key,
          id: prev?.id,
          username: p.username,
          path: p.remote_path,
          uploaded: prev?.uploaded ?? 0,
          total: prev?.total ?? 0,
          speed: status === "uploading" ? (prev?.speed ?? 0) : 0,
          status,
          error: p.error ?? null,
        },
      };
      if (!["queued", "requesting", "uploading"].includes(status)) {
        void refreshUploads();
      }
    } else if (ev.type === "SoulseekRoomMessage") {
      const p = ev.payload as { room?: string; from_self?: boolean };
      if (p.room && activeRoom && p.room.toLowerCase() === activeRoom.toLowerCase()) {
        void loadRoomChat(activeRoom);
      } else if (p.room && !p.from_self) {
        const key = p.room.toLowerCase();
        unreadRooms = { ...unreadRooms, [key]: (unreadRooms[key] ?? 0) + 1 };
      }
    } else if (
      ev.type === "SoulseekRoomJoined" ||
      ev.type === "SoulseekRoomLeft" ||
      ev.type === "SoulseekRoomUserJoined" ||
      ev.type === "SoulseekRoomUserLeft"
    ) {
      void refreshRooms();
    } else if (ev.type === "SoulseekRoomListUpdated") {
      void refreshRoomDirectory();
    }
  }

  async function handleConnect() {
    errorMsg = null;
    infoMsg = null;
    connecting = true;
    try {
      await soulseekConnect({
        server_addr: serverAddr.trim(),
        username: username.trim(),
        password,
        listen_port: Number(listenPort) || 2234,
      });
      await refreshStatus();
      infoMsg = "Conectado a la red Soulseek.";
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      connecting = false;
    }
  }

  async function handleDisconnect() {
    errorMsg = null;
    infoMsg = null;
    connecting = true;
    try {
      await soulseekDisconnect();
      await refreshStatus();
      infoMsg = "Desconectado de Soulseek.";
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      connecting = false;
    }
  }

  async function handleIndexShares() {
    errorMsg = null;
    infoMsg = null;
    indexingShares = true;
    try {
      const dirs = sharesInput
        .split(/[\n,]+/)
        .map((d) => d.trim())
        .filter((d) => d.length > 0);
      indexedCount = await soulseekUpdateShares(dirs);
      infoMsg = `Compartidos indexados: ${indexedCount} archivos.`;
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      indexingShares = false;
    }
  }

  async function handleSearch() {
    const q = searchQuery.trim();
    if (!q) return;
    errorMsg = null;
    infoMsg = null;
    searching = true;
    stopSearchPolling();
    try {
      const id = await soulseekSearch(q);
      activeSearchId = id;
      searchResults = await soulseekSearchResults(id);

      let ticks = 0;
      searchPollTimer = setInterval(async () => {
        ticks += 1;
        if (!activeSearchId || ticks > 12) {
          stopSearchPolling();
          searching = false;
          return;
        }
        try {
          searchResults = await soulseekSearchResults(activeSearchId);
        } catch {
          // keep polling
        }
      }, 1000);
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
      searching = false;
    }
  }

  function groupKey(group: AlbumSearchGroup): string {
    return `${group.username}::${group.folder}`;
  }

  async function handleEnqueueAlbum(group: AlbumSearchGroup) {
    const key = groupKey(group);
    enqueuingKey = key;
    errorMsg = null;
    infoMsg = null;
    try {
      // LOTE N6b: encolar audio + sidecars (.cue/.log/.m3u…) de la misma carpeta,
      // para no perder p.ej. el CUE de una imagen FLAC. El contrato del daemon
      // (SoulseekEnqueueRequest.files) no cambia: solo llegan más paths.
      const files = [...group.files, ...(group.sidecars ?? [])].map((f) => f.path);
      const ids = await soulseekEnqueueAlbum(group.username, files, null);
      infoMsg = `Encolados ${ids.length} archivos de ${group.username}.`;
      await refreshDownloads();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      enqueuingKey = null;
    }
  }

  async function handleCancelDownload(id: string) {
    errorMsg = null;
    try {
      await soulseekCancelDownload(id);
      await refreshDownloads();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function handleProcessStaged() {
    errorMsg = null;
    infoMsg = null;
    try {
      const scheduled = await soulseekProcessStagedDownloads();
      infoMsg =
        scheduled > 0
          ? `Procesando ${scheduled} lote(s) pendiente(s) en staging...`
          : "No hay lotes en staging listos para procesar.";
      await refreshDownloads();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    }
  }

  onMount(() => {
    void refreshStatus();
    void refreshAntiLeecher();
    void refreshDownloads();
    void refreshContacts();
    void refreshUploads();
    void refreshRooms();
    void refreshRoomDirectory();
    void subscribeEvents(handleEvent).then((fn) => {
      unlistenEvents = fn;
    });
    downloadsPollTimer = setInterval(() => {
      void refreshDownloads();
      void refreshStatus();
      void refreshContacts();
      void refreshUploads();
      void refreshRooms();
    }, 3000);
  });

  onDestroy(() => {
    stopSearchPolling();
    if (downloadsPollTimer !== null) {
      clearInterval(downloadsPollTimer);
      downloadsPollTimer = null;
    }
    if (unlistenEvents !== null) {
      unlistenEvents();
      unlistenEvents = null;
    }
  });
</script>

<section class="soulseek-panel">
  <header class="view-head">
    <div>
      <p class="eyebrow">Red P2P</p>
      <h2 class="view-title">Soulseek</h2>
      <p class="view-sub">Búsqueda por álbumes, índice compartido y cola de descargas</p>
    </div>
    <div class="status-badge" class:connected={status.connected}>
      <span class="dot"></span>
      {#if status.connected}
        Conectado{status.listen_port ? ` · puerto ${status.listen_port}` : ""}
      {:else}
        Desconectado
      {/if}
    </div>
  </header>

  <div class="card connect-bar">
    <div class="field-row">
      <label class="field">
        <span>Servidor</span>
        <input type="text" bind:value={serverAddr} placeholder="server.slsknet.org:2242" />
      </label>
      <label class="field">
        <span>Usuario</span>
        <input type="text" bind:value={username} placeholder="tu_usuario" />
      </label>
      <label class="field">
        <span>Contraseña</span>
        <input type="password" bind:value={password} placeholder="••••••••" />
      </label>
      <label class="field port-field">
        <span>Puerto</span>
        <input type="number" bind:value={listenPort} min="1024" max="65535" />
      </label>
      <div class="actions-cell">
        {#if status.connected}
          <button class="btn-secondary" disabled={connecting} onclick={handleDisconnect}>
            {connecting ? "Desconectando..." : "Desconectar"}
          </button>
          <button class="btn-ghost" type="button" onclick={handleToggleAway}>
            {away ? "Volver en línea" : "Modo ausente"}
          </button>
        {:else}
          <button
            class="btn-primary"
            disabled={connecting || !username.trim()}
            onclick={handleConnect}
          >
            {connecting ? "Conectando..." : "Conectar"}
          </button>
        {/if}
        <button
          class="btn-ghost"
          type="button"
          onclick={() => (showShares = !showShares)}
        >
          {showShares ? "Ocultar compartidos" : "Compartidos"}
        </button>
      </div>
    </div>

    {#if showShares}
      <div class="shares-drawer">
        <label class="field full">
          <span>Carpetas compartidas (separadas por coma o salto de línea)</span>
          <textarea
            rows="2"
            bind:value={sharesInput}
            oninput={() => (sharesTouched = true)}
            placeholder="/ruta/a/tu/musica"
          ></textarea>
        </label>
        <div class="shares-actions">
          <button
            class="btn-secondary"
            disabled={indexingShares}
            onclick={handleIndexShares}
          >
            {indexingShares ? "Indexando..." : "Indexar compartidos"}
          </button>
          {#if indexedCount !== null}
            <span class="muted">{indexedCount} archivos indexados</span>
          {/if}
        </div>
      </div>
    {/if}
  </div>

  <details class="card anti-card">
    <summary>
      <span>Anti-leecher</span>
      <span class="muted">
        {antiEnabled ? "Activo" : "Desactivado"}
        {antiLeecher ? ` · ${antiLeecher.cached_verdicts} veredictos en caché` : ""}
      </span>
    </summary>
    <div class="anti-form">
      <label class="anti-toggle">
        <input type="checkbox" bind:checked={antiEnabled} />
        <span>Compartir solo con peers que comparten música</span>
      </label>
      <div class="field-row">
        <label class="field">
          <span>Mín. ficheros</span>
          <input type="number" min="0" bind:value={antiMinFiles} />
        </label>
        <label class="field">
          <span>Mín. carpetas</span>
          <input type="number" min="0" bind:value={antiMinFolders} />
        </label>
        <label class="field">
          <span>Mín. tamaño (MB)</span>
          <input type="number" min="0" bind:value={antiMinMb} />
        </label>
      </div>
      <div class="field-row">
        <label class="field">
          <span>Permitidos (separados por coma)</span>
          <textarea rows="2" bind:value={antiAllowlist} placeholder="amigo1, amigo2"></textarea>
        </label>
        <label class="field">
          <span>Bloqueados (separados por coma)</span>
          <textarea rows="2" bind:value={antiBlocklist} placeholder="leecher1"></textarea>
        </label>
      </div>
      <div class="shares-actions">
        <button
          class="btn-secondary"
          type="button"
          disabled={savingAnti}
          onclick={handleSaveAntiLeecher}
        >
          {savingAnti ? "Guardando..." : "Guardar anti-leecher"}
        </button>
      </div>
    </div>
  </details>

  {#if errorMsg}
    <div class="banner error">{errorMsg}</div>
  {/if}
  {#if infoMsg}
    <div class="banner info">{infoMsg}</div>
  {/if}

  <SoulseekSearchPanel
    bind:searchQuery
    {searching}
    {activeSearchId}
    {searchResults}
    {enqueuingKey}
    onSearch={handleSearch}
    onEnqueueAlbum={handleEnqueueAlbum}
  />

  <SoulseekSocialPanel
    {contacts}
    bind:newContact
    {addingContact}
    {unreadPeers}
    {browseUser}
    {browseFiles}
    {browsing}
    {browseEnqueuing}
    {chatPeer}
    {chatMessages}
    bind:chatInput
    {sendingChat}
    onAddContact={handleAddContact}
    onRemoveContact={handleRemoveContact}
    onRefreshContact={handleRefreshContact}
    onOpenChat={openChat}
    onCloseChat={() => {
      chatPeer = null;
      chatMessages = [];
    }}
    onSendChat={handleSendChat}
    onBrowseUser={handleBrowseUser}
    onCloseBrowse={() => {
      browseUser = null;
      browseFiles = [];
    }}
    onDownloadBrowseFile={handleDownloadBrowseFile}
  />

  <SoulseekRoomsPanel
    {rooms}
    {roomDirectory}
    bind:newRoom
    {joiningRoom}
    {activeRoom}
    {roomMessages}
    bind:roomInput
    {sendingRoom}
    bind:roomSearchQuery
    {roomSearching}
    {unreadRooms}
    onJoinRoom={handleJoinRoom}
    onLeaveRoom={handleLeaveRoom}
    onOpenRoomChat={openRoomChat}
    onCloseRoomChat={() => {
      activeRoom = null;
      roomMessages = [];
    }}
    onRefreshRoomDirectory={handleRefreshRoomDirectory}
    onRoomSearch={handleRoomSearch}
    onSendRoomMessage={handleSendRoomMessage}
    onOpenChat={openChat}
    onBrowseUser={handleBrowseUser}
  />

  <SoulseekTransfersPanel
    {uploadList}
    bind:uploadLimitInput
    {downloads}
    {loadingDownloads}
    onApplyUploadLimit={handleApplyUploadLimit}
    onCancelUpload={handleCancelUpload}
    onProcessStaged={handleProcessStaged}
    onRefreshDownloads={refreshDownloads}
    onCancelDownload={handleCancelDownload}
  />
</section>

<style>
  .soulseek-panel {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    color: var(--text-primary);
  }

  .status-badge {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.36rem 0.8rem;
    border-radius: 999px;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  .status-badge .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--text-muted);
  }

  .status-badge.connected {
    border-color: rgba(147, 184, 157, 0.35);
    color: var(--ok);
  }

  .status-badge.connected .dot {
    background: var(--ok);
  }

  .card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg);
    padding: 1rem 1.1rem;
  }

  .field-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
    align-items: flex-end;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 0.32rem;
    flex: 1 1 160px;
  }

  .field.port-field {
    flex: 0 0 95px;
  }

  .field.full {
    flex: 1 1 100%;
  }

  .field span {
    font-size: 0.68rem;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .field input,
  .field textarea {
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--text-primary);
    padding: 0.48rem 0.68rem;
    font-size: 0.85rem;
  }

  .field input:focus,
  .field textarea:focus {
    outline: none;
    border-color: var(--accent);
  }

  .actions-cell {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    flex-wrap: wrap;
  }

  .shares-drawer {
    margin-top: 0.85rem;
    padding-top: 0.85rem;
    border-top: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .shares-actions {
    display: flex;
    align-items: center;
    gap: 0.75rem;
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

  .btn-secondary {
    background: var(--bg-elevated);
    border-color: var(--border-subtle);
    color: var(--text-primary);
  }

  .btn-secondary:hover:not(:disabled) {
    border-color: var(--border-strong);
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

  .banner {
    padding: 0.65rem 0.9rem;
    border-radius: var(--radius-md);
    font-size: 0.84rem;
  }

  .banner.error {
    background: var(--danger-soft);
    border: 1px solid rgba(214, 134, 126, 0.35);
    color: var(--danger);
  }

  .banner.info {
    background: var(--ok-soft);
    border: 1px solid rgba(147, 184, 157, 0.35);
    color: var(--ok);
  }

  .muted {
    color: var(--text-secondary);
    font-size: 0.78rem;
  }

  .anti-card summary {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    cursor: pointer;
    font-weight: 600;
    font-size: 0.9rem;
  }

  .anti-form {
    margin-top: 0.85rem;
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .anti-toggle {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.8rem;
    color: var(--text-secondary);
  }
</style>
