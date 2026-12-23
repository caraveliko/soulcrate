<script lang="ts">
  import { onMount } from "svelte";
  import { resolveConfirm, subscribeConfirm, type ConfirmRequest } from "./confirm";
  import Icon from "./Icon.svelte";

  let request = $state<ConfirmRequest | null>(null);
  let confirmButton = $state<HTMLButtonElement | undefined>();
  const MAX_DETAIL_LINES = 200;

  onMount(() =>
    subscribeConfirm((next) => {
      request = next;
      if (next) {
        queueMicrotask(() => confirmButton?.focus());
      }
    }),
  );

  function handleKeydown(event: KeyboardEvent) {
    if (!request) return;
    if (event.key === "Escape") {
      event.preventDefault();
      resolveConfirm(false);
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if request}
  <div
    class="confirm-backdrop"
    role="presentation"
    onclick={(event) => {
      if (event.target === event.currentTarget) resolveConfirm(false);
    }}
  >
    <div
      class="confirm-card"
      role="dialog"
      aria-modal="true"
      aria-labelledby="confirm-title"
      aria-describedby="confirm-message"
    >
      <header class="confirm-head">
        <span class="confirm-icon" class:danger={request.danger}>
          <Icon name="shield" size={18} />
        </span>
        <div>
          <h3 id="confirm-title">{request.title}</h3>
          <p id="confirm-message">{request.message}</p>
        </div>
      </header>

      {#if request.details && request.details.length > 0}
        <div class="confirm-details" aria-label="Detalle de cambios">
          <ul>
            {#each request.details.slice(0, MAX_DETAIL_LINES) as line, i (i)}
              <li>{line}</li>
            {/each}
          </ul>
          {#if request.details.length > MAX_DETAIL_LINES}
            <p class="more">
              … y {request.details.length - MAX_DETAIL_LINES} línea(s) más.
            </p>
          {/if}
        </div>
      {/if}

      <footer class="confirm-actions">
        <button type="button" class="btn secondary" onclick={() => resolveConfirm(false)}>
          {request.cancelLabel ?? "Cancelar"}
        </button>
        <button
          type="button"
          class="btn"
          class:danger={request.danger}
          bind:this={confirmButton}
          onclick={() => resolveConfirm(true)}
        >
          {request.confirmLabel ?? "Confirmar"}
        </button>
      </footer>
    </div>
  </div>
{/if}

<style>
  .confirm-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1200;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1.5rem;
    background: rgba(8, 6, 4, 0.68);
    backdrop-filter: blur(4px);
  }

  .confirm-card {
    width: min(620px, 100%);
    max-height: min(82vh, 760px);
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding: 1.15rem 1.25rem 1.05rem;
    background: var(--bg-surface);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
  }

  .confirm-head {
    display: flex;
    gap: 0.85rem;
    align-items: flex-start;
  }

  .confirm-icon {
    flex: none;
    display: grid;
    place-items: center;
    width: 2.1rem;
    height: 2.1rem;
    border-radius: 999px;
    color: var(--accent);
    background: var(--accent-soft);
    border: 1px solid rgba(201, 160, 106, 0.28);
  }

  .confirm-icon.danger {
    color: var(--danger);
    background: var(--danger-soft);
    border-color: rgba(217, 139, 122, 0.3);
  }

  .confirm-head h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.12rem;
    font-weight: 600;
    color: var(--text-primary);
  }

  .confirm-head p {
    margin: 0.35rem 0 0;
    color: var(--text-secondary);
    font-size: 0.86rem;
    line-height: 1.45;
  }

  .confirm-details {
    overflow: auto;
    max-height: 300px;
    padding: 0.7rem 0.85rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
  }

  .confirm-details ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 0.28rem;
  }

  .confirm-details li {
    font-family: var(--font-mono);
    font-size: 0.74rem;
    line-height: 1.4;
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }

  .confirm-details .more {
    margin: 0.45rem 0 0;
    font-size: 0.75rem;
    color: var(--text-muted);
  }

  .confirm-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.55rem;
  }

  .btn {
    padding: 0.52rem 0.95rem;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    font: inherit;
    font-size: 0.82rem;
    font-weight: 600;
    cursor: pointer;
    color: var(--accent-contrast);
    background: var(--accent);
    transition:
      background 0.15s ease,
      border-color 0.15s ease,
      color 0.15s ease;
  }

  .btn:hover {
    background: var(--accent-hover);
  }

  .btn:focus-visible {
    outline: none;
    box-shadow: var(--ring);
  }

  .btn.secondary {
    color: var(--text-secondary);
    background: transparent;
    border-color: var(--border-strong);
  }

  .btn.secondary:hover {
    color: var(--text-primary);
    background: var(--bg-hover);
  }

  .btn.danger {
    color: #1f0e0a;
    background: var(--danger);
  }

  .btn.danger:hover {
    background: #e6a091;
  }
</style>
