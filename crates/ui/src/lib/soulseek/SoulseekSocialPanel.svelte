<script lang="ts">
  import { tick } from "svelte";
  import type { SoulseekChatMessage, SoulseekContact, SoulseekFileEntry } from "../types";
  import { contactStatusLabel, formatMb, formatSpeed, formatTimestamp } from "./format";

  interface Props {
    contacts: SoulseekContact[];
    newContact: string;
    addingContact: boolean;
    unreadPeers: Record<string, number>;
    browseUser: string | null;
    browseFiles: SoulseekFileEntry[];
    browsing: boolean;
    browseEnqueuing: string | null;
    chatPeer: string | null;
    chatMessages: SoulseekChatMessage[];
    chatInput: string;
    sendingChat: boolean;
    onAddContact: () => void | Promise<void>;
    onRemoveContact: (username: string) => void | Promise<void>;
    onRefreshContact: (username: string) => void | Promise<void>;
    onOpenChat: (username: string) => void | Promise<void>;
    onCloseChat: () => void;
    onSendChat: () => void | Promise<void>;
    onBrowseUser: (username: string) => void | Promise<void>;
    onCloseBrowse: () => void;
    onDownloadBrowseFile: (file: SoulseekFileEntry) => void | Promise<void>;
  }

  let {
    contacts,
    newContact = $bindable(),
    addingContact,
    unreadPeers,
    browseUser,
    browseFiles,
    browsing,
    browseEnqueuing,
    chatPeer,
    chatMessages,
    chatInput = $bindable(),
    sendingChat,
    onAddContact,
    onRemoveContact,
    onRefreshContact,
    onOpenChat,
    onCloseChat,
    onSendChat,
    onBrowseUser,
    onCloseBrowse,
    onDownloadBrowseFile,
  }: Props = $props();

  let chatListEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    const _len = chatMessages.length;
    void tick().then(() => {
      if (chatListEl) {
        chatListEl.scrollTop = chatListEl.scrollHeight;
      }
    });
  });
</script>

<div class="card contacts-card">
  <div class="section-head">
    <h3>Usuarios añadidos ({contacts.length})</h3>
    <form
      class="inline-form"
      onsubmit={(e) => {
        e.preventDefault();
        void onAddContact();
      }}
    >
      <input
        type="text"
        bind:value={newContact}
        placeholder="Añadir usuario..."
        disabled={addingContact}
      />
      <button class="btn-primary" type="submit" disabled={addingContact || !newContact.trim()}>
        {addingContact ? "Añadiendo..." : "Añadir"}
      </button>
    </form>
  </div>
  {#if contacts.length === 0}
    <p class="muted">
      Aún no has añadido usuarios. Añade amigos para ver su estado y chatear con ellos.
    </p>
  {:else}
    <ul class="contact-list">
      {#each contacts as contact (contact.username)}
        <li class="contact-row">
          <span class="peer-name">@{contact.username}</span>
          {#if (unreadPeers[contact.username.toLowerCase()] ?? 0) > 0}
            <span class="unread-badge">{unreadPeers[contact.username.toLowerCase()]}</span>
          {/if}
          <span
            class="status-pill"
            class:online={contact.status === 2}
            class:away={contact.status === 1}
          >
            {contactStatusLabel(contact.status)}
          </span>
          <span class="muted"
            >{contact.shared_files} ficheros · {contact.shared_folders} carpetas</span
          >
          <span class="muted">{formatSpeed(contact.avg_speed_bps)}</span>
          <span class="contact-actions">
            <button class="btn-ghost" type="button" onclick={() => onOpenChat(contact.username)}>
              Chatear
            </button>
            <button
              class="btn-ghost"
              type="button"
              onclick={() => onBrowseUser(contact.username)}
            >
              Explorar
            </button>
            <button
              class="btn-ghost"
              type="button"
              onclick={() => onRefreshContact(contact.username)}
            >
              Actualizar
            </button>
            <button
              class="btn-danger"
              type="button"
              onclick={() => onRemoveContact(contact.username)}
            >
              Quitar
            </button>
          </span>
        </li>
      {/each}
    </ul>
  {/if}
</div>

{#if browseUser}
  <div class="card browse-card">
    <div class="section-head">
      <h3>Archivos de @{browseUser} ({browseFiles.length})</h3>
      <button class="btn-ghost" type="button" onclick={onCloseBrowse}>
        Cerrar
      </button>
    </div>
    {#if browsing}
      <p class="muted">Cargando archivos compartidos...</p>
    {:else if browseFiles.length === 0}
      <p class="muted">Sin archivos visibles.</p>
    {:else}
      <ul class="track-list browse-list">
        {#each browseFiles as file (file.path)}
          <li>
            <span class="track-path" title={file.path}>{file.path}</span>
            <span class="track-info">
              {file.extension.toUpperCase()}
              {file.bitrate_kbps ? ` · ${file.bitrate_kbps} kbps` : ""}
              {file.duration_secs ? ` · ${Math.round(file.duration_secs / 60)} min` : ""}
              · {formatMb(file.size_bytes)}
            </span>
            <button
              class="btn-ghost"
              type="button"
              disabled={browseEnqueuing === file.path}
              onclick={() => onDownloadBrowseFile(file)}
            >
              {browseEnqueuing === file.path ? "..." : "Descargar"}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}

{#if chatPeer}
  <div class="card chat-card">
    <div class="section-head">
      <h3>Chat con @{chatPeer}</h3>
      <button class="btn-ghost" type="button" onclick={onCloseChat}>
        Cerrar
      </button>
    </div>
    <div class="chat-messages" bind:this={chatListEl}>
      {#if chatMessages.length === 0}
        <p class="muted">Sin mensajes todavía.</p>
      {:else}
        {#each chatMessages as msg (msg.id)}
          <div class="chat-bubble" class:mine={msg.direction === "out"}>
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
        void onSendChat();
      }}
    >
      <input
        type="text"
        bind:value={chatInput}
        placeholder={`Mensaje para @${chatPeer}...`}
        disabled={sendingChat}
      />
      <button class="btn-primary" type="submit" disabled={sendingChat || !chatInput.trim()}>
        {sendingChat ? "Enviando..." : "Enviar"}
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

  .status-pill.away {
    background: var(--accent-soft);
    border-color: rgba(201, 160, 106, 0.3);
    color: var(--accent);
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

  .track-list {
    margin: 0.75rem 0 0;
    padding: 0.65rem 0 0;
    border-top: 1px solid var(--border-subtle);
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .track-list li {
    display: flex;
    justify-content: space-between;
    gap: 0.75rem;
    font-size: 0.76rem;
    color: var(--text-secondary);
  }

  .browse-list li {
    align-items: center;
  }

  .track-path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .track-info {
    color: var(--text-muted);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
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
