<script lang="ts">
  import { getAlbumCoverUrl, listAlbumsPage } from "../api";
  import { groupGenresByFamily } from "../stores/genres";
  import type { FacetCount } from "../types";

  interface Props {
    genres: FacetCount[];
    searchQuery: string;
    onSelectGenre: (genreName: string) => void;
  }

  let { genres, searchQuery, onSelectGenre }: Props = $props();

  let selectedFamily = $state<string>("all");
  let sortMode = $state<"count" | "alpha">("count");
  let mosaicIds = $state<Record<string, string[]>>({});
  let inflight = new Set<string>();

  const filtered = $derived(
    searchQuery.trim()
      ? genres.filter((g) => g.name.toLowerCase().includes(searchQuery.trim().toLowerCase()))
      : genres,
  );

  const allFamilies = $derived(groupGenresByFamily(filtered, sortMode));

  const visibleFamilies = $derived(
    selectedFamily === "all"
      ? allFamilies
      : allFamilies.filter((f) => f.id === selectedFamily),
  );

  async function ensureMosaic(genreName: string) {
    if (mosaicIds[genreName] || inflight.has(genreName)) return;
    inflight.add(genreName);
    try {
      const page = await listAlbumsPage({
        genre: genreName,
        limit: 4,
        offset: 0,
        sort: "year",
        direction: "desc",
      });
      mosaicIds = { ...mosaicIds, [genreName]: page.items.map((a) => a.id) };
    } catch {
      mosaicIds = { ...mosaicIds, [genreName]: [] };
    } finally {
      inflight.delete(genreName);
    }
  }

  function observeGenre(node: HTMLElement, genreName: string) {
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          void ensureMosaic(genreName);
          obs.disconnect();
        }
      },
      { rootMargin: "300px" },
    );
    obs.observe(node);
    return {
      destroy() {
        obs.disconnect();
      },
    };
  }
</script>

<div class="genres-view">
  <div class="genres-toolbar">
    <div class="family-pills" role="tablist" aria-label="Familias de géneros">
      <button
        type="button"
        class="fam-pill"
        class:active={selectedFamily === "all"}
        onclick={() => (selectedFamily = "all")}
      >
        Todas las familias
      </button>
      {#each allFamilies as fam (fam.id)}
        <button
          type="button"
          class="fam-pill"
          class:active={selectedFamily === fam.id}
          onclick={() => (selectedFamily = fam.id)}
        >
          <span class="fam-dot" style={`background: hsl(${fam.hue} 48% 60%)`}></span>
          {fam.label}
          <span class="fam-cnt mono">{fam.genres.length}</span>
        </button>
      {/each}
    </div>

    <div class="sort-toggle" role="group" aria-label="Ordenar géneros">
      <button
        type="button"
        class:active={sortMode === "count"}
        onclick={() => (sortMode = "count")}
      >
        Álbumes
      </button>
      <button
        type="button"
        class:active={sortMode === "alpha"}
        onclick={() => (sortMode = "alpha")}
      >
        A–Z
      </button>
    </div>
  </div>

  {#if visibleFamilies.length === 0}
    <div class="empty-state">
      <h3>Sin géneros</h3>
      <p>No hay géneros que coincidan con tu búsqueda.</p>
    </div>
  {:else}
    {#each visibleFamilies as fam (fam.id)}
      <section class="family-section">
        <div class="family-head">
          <span class="fam-dot lg" style={`background: hsl(${fam.hue} 48% 60%)`}></span>
          <h3>{fam.label}</h3>
          <span class="fam-meta mono">
            {fam.genres.length} género{fam.genres.length === 1 ? "" : "s"} · {fam.totalAlbums} álbum{fam.totalAlbums === 1 ? "" : "es"}
          </span>
        </div>

        <div class="genre-grid">
          {#each fam.genres as g (g.name)}
            {@const ids = mosaicIds[g.name] ?? []}
            <button
              type="button"
              class="genre-card"
              style={`--ghue: ${fam.hue}`}
              use:observeGenre={g.name}
              onclick={() => onSelectGenre(g.name)}
            >
              {#if ids.length > 0}
                <div class="genre-mosaic" aria-hidden="true">
                  {#each ids.slice(0, 4) as albumId (albumId)}
                    <img
                      src={getAlbumCoverUrl(albumId, 200)}
                      alt=""
                      loading="lazy"
                    />
                  {/each}
                </div>
              {/if}
              <div class="genre-scrim" aria-hidden="true"></div>
              <div class="genre-content">
                <span class="genre-name">{g.name}</span>
                <span class="genre-count mono">
                  {g.count} álbum{g.count === 1 ? "" : "es"}
                </span>
              </div>
            </button>
          {/each}
        </div>
      </section>
    {/each}
  {/if}
</div>

<style>
  .genres-view {
    display: flex;
    flex-direction: column;
    gap: 1.2rem;
  }

  .genres-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .family-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .fam-pill {
    display: inline-flex;
    align-items: center;
    gap: 0.42rem;
    padding: 0.32rem 0.72rem;
    border-radius: 999px;
    border: 1px solid var(--border-subtle);
    background: var(--bg-surface);
    color: var(--text-secondary);
    font-size: 0.76rem;
    font-weight: 500;
    transition: border-color 0.14s ease, background 0.14s ease, color 0.14s ease;
  }

  .fam-pill:hover:not(:disabled) {
    background: var(--bg-elevated);
    border-color: var(--border-strong);
    color: var(--text-primary);
  }

  .fam-pill.active {
    background: var(--accent-soft);
    border-color: rgba(201, 160, 106, 0.5);
    color: var(--text-primary);
  }

  .fam-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex-shrink: 0;
  }

  .fam-dot.lg {
    width: 9px;
    height: 9px;
  }

  .fam-cnt {
    font-size: 0.68rem;
    color: var(--text-muted);
  }

  .sort-toggle {
    display: inline-flex;
    padding: 2px;
    gap: 2px;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: 8px;
  }

  .sort-toggle button {
    border: 0;
    background: transparent;
    color: var(--text-muted);
    font-size: 0.72rem;
    font-weight: 600;
    padding: 0.24rem 0.6rem;
    border-radius: 6px;
  }

  .sort-toggle button.active {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .family-section {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .family-head {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding-bottom: 0.35rem;
    border-bottom: 1px solid var(--border-subtle);
  }

  .family-head h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.05rem;
    font-weight: 600;
  }

  .fam-meta {
    margin-left: auto;
    font-size: 0.7rem;
    color: var(--text-muted);
  }

  .genre-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(196px, 1fr));
    gap: 0.85rem;
  }

  .genre-card {
    position: relative;
    display: flex;
    align-items: flex-end;
    min-height: 112px;
    padding: 0.85rem 0.95rem;
    border-radius: 10px;
    border: 1px solid var(--border-subtle);
    background: linear-gradient(
      145deg,
      hsl(var(--ghue, 34) 22% 18%) 0%,
      hsl(var(--ghue, 34) 16% 11%) 100%
    );
    overflow: hidden;
    text-align: left;
    content-visibility: auto;
    contain-intrinsic-size: auto 112px;
    transition:
      transform 0.16s ease,
      border-color 0.16s ease,
      box-shadow 0.16s ease;
  }

  .genre-card:hover,
  .genre-card:focus-visible {
    transform: translateY(-2px);
    border-color: hsl(var(--ghue, 34) 40% 48%);
    box-shadow: 0 12px 26px rgba(0, 0, 0, 0.44);
    outline: none;
  }

  .genre-mosaic {
    position: absolute;
    inset: 0;
    display: grid;
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
    opacity: 0.58;
    transition: transform 0.35s ease, opacity 0.25s ease;
  }

  .genre-card:hover .genre-mosaic {
    transform: scale(1.04);
    opacity: 0.76;
  }

  .genre-mosaic img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .genre-scrim {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      180deg,
      rgba(16, 13, 10, 0.25) 0%,
      rgba(16, 13, 10, 0.88) 100%
    );
  }

  .genre-content {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    gap: 0.18rem;
  }

  .genre-name {
    font-size: 0.98rem;
    font-weight: 650;
    color: var(--text-primary);
    line-height: 1.2;
    text-shadow: 0 2px 8px rgba(0, 0, 0, 0.65);
  }

  .genre-count {
    font-size: 0.72rem;
    color: rgba(241, 229, 211, 0.78);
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
</style>
