<script lang="ts">
  import { tick } from "svelte";
  import type { SoulseekRoom, SoulseekRoomMessage, SoulseekRoomSummary } from "../types";
  import { contactStatusLabel, formatTimestamp } from "./format";

  interface Props {
    rooms: SoulseekRoom[];
    roomDirectory: SoulseekRoomSummary[];
    newRoom: string;
    joiningRoom: boolean;
    activeRoom: string | null;
    roomMessages: SoulseekRoomMessage[];
    roomInput: string;
    sendingRoom: boolean;
    roomSearchQuery: string;
    roomSearching: boolean;
    unreadRooms: Record<string, number>;
    onJoinRoom: (roomName?: string) => void | Promise<void>;
    onLeaveRoom: (room: string) => void | Promise<void>;
    onOpenRoomChat: (room: string) => void | Promise<void>;
    onCloseRoomChat: () => void;
    onRefreshRoomDirectory: () => void | Promise<void>;
    onRoomSearch: () => void | Promise<void>;
    onSendRoomMessage: () => void | Promise<void>;
    onOpenChat: (username: string) => void | Promise<void>;
    onBrowseUser: (username: string) => void | Promise<void>;
  }

  let {
    rooms,
    roomDirectory,
    newRoom = $bindable(),
    joiningRoom,
    activeRoom,
    roomMessages,
    roomInput = $bindable(),
    sendingRoom,
    roomSearchQuery = $bindable(),
    roomSearching,
    unreadRooms,
    onJoinRoom,
    onLeaveRoom,
    onOpenRoomChat,
    onCloseRoomChat,
    onRefreshRoomDirectory,
    onRoomSearch,
    onSendRoomMessage,
    onOpenChat,
    onBrowseUser,
  }: Props = $props();

  let roomChatEl = $state<HTMLDivElement | null>(null);

  function activeRoomDetails(): SoulseekRoom | undefined {
    if (!activeRoom) return undefined;
    const key = activeRoom.toLowerCase();
    return rooms.find((r) => r.name.toLowerCase() === key);
  }

  $effect(() => {
    const _len = roomMessages.length;
    void tick().then(() => {
      if (roomChatEl) {
        roomChatEl.scrollTop = roomChatEl.scrollHeight;
      }
    });
  });
</script>

<div class="card rooms-card">
  <div class="section-head">
    <h3>Salas de chat ({rooms.length})</h3>
    <form
      class="inline-form"
      onsubmit={(e) => {
        e.preventDefault();
        void onJoinRoom();
      }}
    >
      <input
        type="text"
        bind:value={newRoom}
        placeholder="Nombre de sala..."
        disabled={joiningRoom}
      />
      <button class="btn-primary" type="submit" disabled={joiningRoom || !newRoom.trim()}>
        {joiningRoom ? "Entrando..." : "Unirse"}
      </button>
    </form>
  </div>
  {#if rooms.length === 0}
    <p class="muted">No estás en ninguna sala. Únete por nombre o explora el directorio.</p>
  {:else}
    <ul class="contact-list">
      {#each rooms as room (room.name)}
        <li class="contact-row">
          <span class="peer-name">#{room.name}</span>
          {#if (unreadRooms[room.name.toLowerCase()] ?? 0) > 0}
            <span class="unread-badge">{unreadRooms[room.name.toLowerCase()]}</span>
          {/if}
          <span class="status-pill online">{room.users.length} usuarios</span>
          {#if room.owner}
            <span class="muted">Dueño: {room.owner}</span>
          {/if}
          <span class="contact-actions">
            <button class="btn-ghost" type="button" onclick={() => onOpenRoomChat(room.name)}>
              Chatear
            </button>
            <button class="btn-danger" type="button" onclick={() => onLeaveRoom(room.name)}>
              Salir
            </button>
          </span>
        </li>
      {/each}
    </ul>
  {/if}
  <div class="section-head room-directory-head">
    <h4>Directorio</h4>
    <button class="btn-ghost" type="button" onclick={onRefreshRoomDirectory}>
      Actualizar directorio
    </button>
  </div>
  {#if roomDirectory.length === 0}
    <p class="muted">
      Pulsa "Actualizar directorio" para pedir la lista pública de salas al servidor.
    </p>
  {:else}
    <div class="room-directory">
      {#each roomDirectory as entry (entry.name)}
        <button
          class="room-chip"
          type="button"
          onclick={() => onJoinRoom(entry.name)}
          disabled={joiningRoom ||
            rooms.some((room) => room.name.toLowerCase() === entry.name.toLowerCase())}
        >
          <span>#{entry.name}</span>
          <span class="muted">{entry.users}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>

{#if activeRoom}
  {@const roomInfo = activeRoomDetails()}
  <div class="card chat-card room-chat-card">
    <div class="section-head">
      <h3># {activeRoom}</h3>
      <div class="room-chat-actions">
        <form
          class="inline-form room-search-form"
          onsubmit={(e) => {
            e.preventDefault();
            void onRoomSearch();
          }}
        >
          <input
            type="search"
            bind:value={roomSearchQuery}
            placeholder="Buscar en la sala..."
            disabled={roomSearching}
          />
          <button
            class="btn-ghost"
            type="submit"
            disabled={roomSearching || !roomSearchQuery.trim()}
          >
            {roomSearching ? "..." : "Buscar"}
          </button>
        </form>
        {#if roomInfo && roomInfo.users.length > 0}
          <details class="room-users">
            <summary>{roomInfo.users.length} usuarios</summary>
            <ul>
              {#each roomInfo.users as user (user.username)}
                <li>
                  <span class="peer-name">@{user.username}</span>
                  <span class="muted">{contactStatusLabel(user.status)}</span>
                  <button
                    class="btn-ghost"
                    type="button"
                    onclick={() => onOpenChat(user.username)}
                  >
                    Chatear
                  </button>
                  <button
                    class="btn-ghost"
                    type="button"
                    onclick={() => onBrowseUser(user.username)}
                  >
                    Explorar
                  </button>
                </li>
              {/each}
            </ul>
          </details>
        {/if}
        <button class="btn-ghost" type="button" onclick={onCloseRoomChat}>
          Cerrar
        </button>
      </div>
    </div>
    <div class="chat-messages" bind:this={roomChatEl}>
      {#if roomMessages.length === 0}
        <p class="muted">Sin mensajes todavía.</p>
      {:else}
        {#each roomMessages as msg (msg.id)}
          <div class="chat-bubble" class:mine={msg.from_self}>
            {#if !msg.from_self}
              <span class="chat-author">@{msg.username}</span>
            {/if}
            <span class="chat-text">{msg.message}</span>
            <span class="chat-time">{formatTimestamp(msg.timestamp)}</span>
          </div>
        {/each}
      {/if}
    </div>
    <form
      class="chat-form"
      onsubmit={(e) => {
        e.preventDefault();
        void onSendRoomMessage();
      }}
    >
      <input
        type="text"
        bind:value={roomInput}
        placeholder={`Mensaje para #${activeRoom}...`}
        disabled={sendingRoom}
      />
      <button class="btn-primary" type="submit" disabled={sendingRoom || !roomInput.trim()}>
        {sendingRoom ? "Enviando..." : "Enviar"}
      </button>
    </form>
  </div>
{/if}

<style>
  .card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg);
    padding: 1rem 1.1rem;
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

  .inline-form {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .inline-form input,
  .chat-form input {
    min-width: 180px;
    flex: 1;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--text-primary);
    padding: 0.48rem 0.68rem;
    font-size: 0.85rem;
  }

  .inline-form input:focus,
  .chat-form input:focus {
    outline: none;
    border-color: var(--accent);
  }

  .room-search-form input {
    min-width: 140px;
    width: 170px;
    flex: none;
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

  .btn-danger {
    background: var(--danger-soft);
    border-color: rgba(214, 134, 126, 0.28);
    color: var(--danger);
    padding: 0.28rem 0.62rem;
    font-size: 0.74rem;
  }

  .btn-danger:hover:not(:disabled) {
    background: rgba(214, 134, 126, 0.22);
  }

  .peer-name {
    color: var(--accent);
    font-weight: 600;
  }

  .muted {
    color: var(--text-secondary);
    font-size: 0.78rem;
  }

  .contact-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .contact-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.6rem;
    padding: 0.5rem 0.6rem;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-elevated);
  }

  .contact-actions {
    margin-left: auto;
    display: flex;
    gap: 0.35rem;
  }

  .status-pill {
    padding: 0.16rem 0.5rem;
    border-radius: 999px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    font-size: 0.7rem;
    color: var(--text-secondary);
  }

  .status-pill.online {
    background: var(--ok-soft);
    border-color: rgba(147, 184, 157, 0.28);
    color: var(--ok);
  }

  .unread-badge {
    min-width: 1.25rem;
    padding: 0.05rem 0.35rem;
    border-radius: 999px;
    background: var(--accent);
    color: var(--accent-contrast);
    font-size: 0.66rem;
    font-weight: 700;
    text-align: center;
    line-height: 1.35;
  }

  .room-directory-head {
    margin-top: 0.75rem;
  }

  .room-directory-head h4 {
    margin: 0;
    font-size: 0.82rem;
    color: var(--text-secondary);
    text-transform: uppercase;
    letter-spacing: 0.08em;
  }

  .room-directory {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .room-chip {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    padding: 0.3rem 0.65rem;
    border-radius: 999px;
    border: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 0.78rem;
    cursor: pointer;
  }

  .room-chip:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .room-chat-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .room-users {
    font-size: 0.75rem;
    color: var(--text-secondary);
  }

  .room-users summary {
    cursor: pointer;
  }

  .room-users ul {
    list-style: none;
    margin: 0.4rem 0 0;
    padding: 0;
    max-height: 160px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .room-users li {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .chat-messages {
    max-height: 260px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    margin-bottom: 0.75rem;
    padding: 0.25rem;
  }

  .chat-bubble {
    max-width: 78%;
    align-self: flex-start;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    padding: 0.45rem 0.65rem;
    border-radius: var(--radius-sm);
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
  }

  .chat-bubble.mine {
    align-self: flex-end;
    background: var(--accent-soft);
    border-color: rgba(201, 160, 106, 0.3);
  }

  .chat-author {
    font-size: 0.68rem;
    color: var(--accent);
  }

  .chat-text {
    font-size: 0.83rem;
    color: var(--text-primary);
    white-space: pre-wrap;
    word-break: break-word;
  }

  .chat-time {
    font-size: 0.65rem;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }

  .chat-form {
    display: flex;
    gap: 0.5rem;
  }
</style>
