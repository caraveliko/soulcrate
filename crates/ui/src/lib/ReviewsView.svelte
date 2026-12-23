<script lang="ts">
  import { onMount } from "svelte";
  import { listPendingReviews, resolveReview } from "./api";
  import Icon from "./Icon.svelte";
  import type { ReviewQueueItem, ScoredCandidate } from "./types";

  let reviews = $state<ReviewQueueItem[]>([]);
  let selectedByReview = $state<Record<string, number>>({});
  let statusMsg = $state("");

  export async function refresh() {
    reviews = await listPendingReviews();
    const next: Record<string, number> = {};
    for (const r of reviews) {
      const cands = parseCandidates(r.candidates_json);
      if (cands.length > 0) {
        next[r.id] = cands[0].release.release_id;
      }
    }
    selectedByReview = next;
  }

  onMount(() => {
    void refresh();
  });

  function parseCandidates(raw: string): ScoredCandidate[] {
    try {
      const parsed = JSON.parse(raw);
      return Array.isArray(parsed) ? (parsed as ScoredCandidate[]) : [];
    } catch {
      return [];
    }
  }

  async function handleResolve(id: string, status: "approved" | "rejected") {
    const relId = status === "approved" ? (selectedByReview[id] ?? null) : null;
    await resolveReview(id, status, relId);
    statusMsg = status === "approved" ? "Revisión aprobada." : "Revisión rechazada.";
    await refresh();
  }
</script>

<section class="reviews-view">
  <header class="view-head">
    <div>
      <p class="eyebrow">Curaduría</p>
      <h2 class="view-title">Revisión Discogs</h2>
      <p class="view-sub">
        Cola de coincidencias con score inferior a 0.85. Selecciona el candidato correcto o descarta el lote.
      </p>
    </div>
    <button class="secondary" onclick={refresh}>
      <Icon name="refresh" size={15} />
      Actualizar
    </button>
  </header>

  {#if statusMsg}
    <div class="status-ok">{statusMsg}</div>
  {/if}

  {#each reviews as item (item.id)}
    {@const candidates = parseCandidates(item.candidates_json)}
    <article class="review-card">
      <header class="rev-head">
        <div class="rev-title">
          <h3>
            {item.detected_artist ?? "Artista desconocido"}
            <span class="sep">—</span>
            {item.detected_album ?? "Álbum desconocido"}
          </h3>
          <div class="mono path">{item.staging_dir}</div>
        </div>
        <div class="rev-meta">
          <span class="badge">{item.track_count} pistas</span>
          <span class="badge score-badge">Mejor score {(item.best_score * 100).toFixed(0)}%</span>
        </div>
      </header>

      {#if candidates.length > 0}
        <div class="cands-list">
          {#each candidates as cand (cand.release.release_id)}
            {@const pct = Math.min(100, Math.max(0, cand.breakdown.total * 100))}
            <label
              class="cand-row"
              class:selected={selectedByReview[item.id] === cand.release.release_id}
            >
              <input
                type="radio"
                name={`rev-${item.id}`}
                checked={selectedByReview[item.id] === cand.release.release_id}
                onchange={() => {
                  selectedByReview = { ...selectedByReview, [item.id]: cand.release.release_id };
                }}
              />
              <div class="cand-info">
                <strong>{cand.release.artist} — {cand.release.title}</strong>
                <span class="cand-sub">
                  {cand.release.year ?? "—"} · {cand.release.label ?? "—"} · {cand.release.tracklist.length} pistas · ID {cand.release.release_id}
                </span>
              </div>
              <div class="cand-score">
                <span class="score-pill">{(cand.breakdown.total * 100).toFixed(0)}%</span>
                <span class="score-track" aria-hidden="true">
                  <span class="score-fill" style={`width: ${pct}%`}></span>
                </span>
              </div>
            </label>
          {/each}
        </div>
      {/if}

      <footer class="rev-actions">
        <button class="danger" onclick={() => handleResolve(item.id, "rejected")}>Rechazar</button>
        <button onclick={() => handleResolve(item.id, "approved")}>
          <Icon name="check" size={14} />
          Aprobar seleccionado
        </button>
      </footer>
    </article>
  {:else}
    <div class="empty-box">
      <span class="empty-icon"><Icon name="check" size={20} /></span>
      <strong>Todo al día</strong>
      <span>No hay álbumes pendientes de revisión manual.</span>
    </div>
  {/each}
</section>

<style>
  .reviews-view {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .status-ok {
    font-size: 0.82rem;
    color: var(--ok);
    background: var(--ok-soft);
    border: 1px solid rgba(147, 184, 157, 0.26);
    padding: 0.55rem 0.8rem;
    border-radius: var(--radius-sm);
  }

  .review-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 1.05rem 1.15rem;
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    box-shadow: var(--shadow-sm);
  }

  .rev-head {
    display: flex;
    justify-content: space-between;
    gap: 1rem;
    align-items: flex-start;
    flex-wrap: wrap;
  }

  .rev-title {
    min-width: 0;
  }

  .rev-title h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.12rem;
    font-weight: 600;
    letter-spacing: 0.01em;
    line-height: 1.25;
  }

  .sep {
    color: var(--text-muted);
    font-weight: 400;
  }

  .path {
    font-size: 0.72rem;
    color: var(--text-muted);
    margin-top: 0.28rem;
    overflow-wrap: anywhere;
  }

  .rev-meta {
    display: flex;
    gap: 0.4rem;
    flex-wrap: wrap;
  }

  .score-badge {
    color: var(--accent);
    border-color: rgba(201, 160, 106, 0.3);
    background: var(--accent-soft);
  }

  .cands-list {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .cand-row {
    display: grid;
    grid-template-columns: auto 1fr auto;
    gap: 0.7rem;
    align-items: center;
    padding: 0.6rem 0.75rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    cursor: pointer;
    transition:
      border-color 0.15s ease,
      background 0.15s ease;
  }

  .cand-row:hover {
    border-color: var(--border-strong);
    background: var(--bg-elevated);
  }

  .cand-row.selected {
    border-color: rgba(201, 160, 106, 0.5);
    background: var(--accent-soft);
  }

  .cand-info {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    min-width: 0;
  }

  .cand-info strong {
    font-size: 0.85rem;
    font-weight: 600;
  }

  .cand-sub {
    font-size: 0.74rem;
    color: var(--text-secondary);
  }

  .cand-score {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 0.3rem;
    min-width: 72px;
  }

  .score-pill {
    font-weight: 700;
    color: var(--accent);
    font-size: 0.82rem;
    font-variant-numeric: tabular-nums;
  }

  .score-track {
    width: 64px;
    height: 4px;
    border-radius: 999px;
    background: rgba(241, 229, 211, 0.12);
    overflow: hidden;
  }

  .score-fill {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--accent);
    transition: width 0.3s ease;
  }

  .rev-actions {
    display: flex;
    gap: 0.5rem;
    justify-content: flex-end;
  }

  .empty-box {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.35rem;
    background: var(--bg-surface);
    border: 1px dashed var(--border-strong);
    border-radius: var(--radius-lg);
    padding: 2.75rem 1.5rem;
    text-align: center;
    color: var(--text-secondary);
    font-size: 0.85rem;
  }

  .empty-icon {
    width: 48px;
    height: 48px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    margin-bottom: 0.35rem;
    background: var(--ok-soft);
    color: var(--ok);
  }

  .empty-box strong {
    color: var(--text-primary);
    font-family: var(--font-display);
    font-size: 1.05rem;
    font-weight: 600;
  }
</style>
