<script lang="ts">
  import Icon from "../Icon.svelte";
  import { groupGenresByFamily } from "../stores/genres";
  import type { FacetCount } from "../types";

  interface Props {
    genres: FacetCount[];
    selectedGenre?: string;
    onSelect: (genre: string | undefined) => void;
  }

  let { genres, selectedGenre, onSelect }: Props = $props();

  let open = $state(false);
  let filterText = $state("");
  let containerEl = $state<HTMLDivElement | undefined>(undefined);

  const filtered = $derived(
    filterText.trim()
      ? genres.filter((g) => g.name.toLowerCase().includes(filterText.trim().toLowerCase()))
      : genres,
  );

  const families = $derived(groupGenresByFamily(filtered, "count"));

  const selectedCount = $derived(
    selectedGenre ? genres.find((g) => g.name === selectedGenre)?.count : undefined,
  );

  function choose(genre: string | undefined) {
    onSelect(genre);
    open = false;
    filterText = "";
  }

  $effect(() => {
    if (!open) return;
    function onDocClick(e: MouseEvent) {
      if (containerEl && !containerEl.contains(e.target as Node)) {
        open = false;
      }
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") open = false;
    }
    document.addEventListener("mousedown", onDocClick);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      window.removeEventListener("keydown", onKey);
    };
  });
</script>

<div class="genre-picker" bind:this={containerEl}>
  <div class="picker-trigger-wrap">
    <button
      type="button"
      class="picker-trigger"
      class:active={!!selectedGenre}
      aria-expanded={open}
      onclick={() => (open = !open)}
    >
      <Icon name="flag" size={13} />
      <span class="trigger-label">{selectedGenre ?? "Todos los géneros"}</span>
      {#if selectedCount !== undefined}
        <span class="trigger-cnt mono">{selectedCount}</span>
      {/if}
      <Icon name={open ? "chevron-down" : "chevron-right"} size={13} />
    </button>
    {#if selectedGenre}
      <button
        type="button"
        class="clear-genre"
        title="Quitar filtro de género"
        aria-label="Quitar filtro de género"
        onclick={() => choose(undefined)}
      >
        <Icon name="x" size={12} />
      </button>
    {/if}
  </div>

  {#if open}
    <div class="picker-popover" role="dialog" aria-label="Seleccionar género">
      <div class="popover-head">
        <input
          type="search"
          bind:value={filterText}
          placeholder="Buscar entre {genres.length} géneros…"
          aria-label="Buscar género"
        />
        <button
          type="button"
          class="secondary sm"
          class:is-all={!selectedGenre}
          onclick={() => choose(undefined)}
        >
          Todos
        </button>
      </div>

      <div class="popover-body">
        {#if families.length === 0}
          <div class="pop-empty">Sin coincidencias</div>
        {:else}
          {#each families as fam (fam.id)}
            <div class="pop-family">
              <div class="pop-fam-head">
                <span class="pop-fam-dot" style={`background: hsl(${fam.hue} 48% 60%)`}></span>
                <span class="pop-fam-label">{fam.label}</span>
                <span class="pop-fam-cnt mono">{fam.totalAlbums}</span>
              </div>
              <div class="pop-fam-items">
                {#each fam.genres as g (g.name)}
                  <button
                    type="button"
                    class="pop-item"
                    class:active={selectedGenre === g.name}
                    onclick={() => choose(g.name)}
                  >
                    <span class="pi-name">{g.name}</span>
                    <span class="pi-cnt mono">{g.count}</span>
                  </button>
                {/each}
              </div>
            </div>
          {/each}
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .genre-picker {
    position: relative;
  }

  .picker-trigger-wrap {
    display: inline-flex;
    align-items: center;
    gap: 0.2rem;
  }

  .picker-trigger {
    display: inline-flex;
    align-items: center;
    gap: 0.42rem;
    padding: 0.34rem 0.68rem;
    font-size: 0.78rem;
    font-weight: 500;
    border-radius: 999px;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    color: var(--text-secondary);
    transition:
      border-color 0.15s ease,
      background 0.15s ease,
      color 0.15s ease;
  }

  .picker-trigger:hover:not(:disabled) {
    background: var(--bg-elevated);
    border-color: var(--border-strong);
    color: var(--text-primary);
  }

  .picker-trigger.active {
    background: var(--accent-soft);
    border-color: rgba(201, 160, 106, 0.5);
    color: var(--text-primary);
  }

  .trigger-cnt {
    font-size: 0.68rem;
    color: var(--accent);
  }

  .clear-genre {
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 999px;
    border: 1px solid var(--border-subtle);
    background: var(--bg-surface);
    color: var(--text-muted);
    display: grid;
    place-items: center;
  }

  .clear-genre:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .picker-popover {
    position: absolute;
    top: calc(100% + 0.4rem);
    left: 0;
    z-index: 35;
    width: min(640px, 86vw);
    max-height: 62vh;
    display: flex;
    flex-direction: column;
    background: #1b1712;
    border: 1px solid var(--border-strong);
    border-radius: 12px;
    box-shadow: 0 22px 48px rgba(0, 0, 0, 0.62);
    overflow: hidden;
  }

  .popover-head {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.6rem 0.7rem;
    background: var(--bg-inset);
    border-bottom: 1px solid var(--border-subtle);
  }

  .popover-head input {
    flex: 1;
    padding: 0.36rem 0.65rem;
    font-size: 0.8rem;
    border-radius: 7px;
  }

  .popover-head .sm {
    padding: 0.34rem 0.68rem;
    font-size: 0.74rem;
  }

  .popover-head .sm.is-all {
    border-color: rgba(201, 160, 106, 0.5);
    color: var(--accent);
  }

  .popover-body {
    overflow-y: auto;
    padding: 0.7rem;
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
  }

  .pop-family {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .pop-fam-head {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    padding-bottom: 0.25rem;
    border-bottom: 1px solid var(--border-subtle);
  }

  .pop-fam-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }

  .pop-fam-label {
    font-size: 0.66rem;
    font-weight: 700;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--text-secondary);
  }

  .pop-fam-cnt {
    margin-left: auto;
    font-size: 0.66rem;
    color: var(--text-muted);
  }

  .pop-fam-items {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(156px, 1fr));
    gap: 0.28rem;
  }

  .pop-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.4rem;
    padding: 0.36rem 0.55rem;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--text-secondary);
    font-size: 0.79rem;
    text-align: left;
  }

  .pop-item:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .pop-item.active {
    background: var(--accent-soft);
    color: var(--text-primary);
    font-weight: 600;
  }

  .pi-name {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .pi-cnt {
    font-size: 0.68rem;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .pop-empty {
    padding: 1.5rem;
    text-align: center;
    color: var(--text-muted);
    font-size: 0.82rem;
  }
</style>
