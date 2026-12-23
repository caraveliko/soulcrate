<script lang="ts">
  import { getTrackCoverUrl } from "../api";
  import Icon from "../Icon.svelte";
  import type { PlayerSnapshot } from "../types";

  interface Props {
    snapshot: PlayerSnapshot;
    onClose: () => void;
    onOpenInEditor: (paths: string[]) => void;
  }

  let { snapshot, onClose, onOpenInEditor }: Props = $props();

  let coverBroken = $state(false);
  let lastTrackId = $state<string | null>(null);

  $effect(() => {
    const tid = snapshot.current_track?.track_id ?? null;
    if (tid !== lastTrackId) {
      lastTrackId = tid;
      coverBroken = false;
    }
  });

  function fmtMs(ms: number): string {
    const totalSec = Math.floor(Math.max(0, ms) / 1000);
    return `${Math.floor(totalSec / 60)}:${String(totalSec % 60).padStart(2, "0")}`;
  }

  function fileExt(path: string): string {
    const dot = path.lastIndexOf(".");
    return dot >= 0 ? path.slice(dot + 1).toUpperCase() : "AUDIO";
  }
</script>

<aside class="inspector" aria-label="Información de reproducción">
  <div class="inspector-head">
    <span class="eyebrow">Reproducción</span>
    <button
      type="button"
      class="close-btn"
      title="Cerrar panel"
      aria-label="Cerrar panel"
      onclick={onClose}
    >
      <Icon name="x" size={14} />
    </button>
  </div>

  {#if snapshot.current_track}
    {@const tr = snapshot.current_track}
    <div class="ins-cover">
      {#if !coverBroken}
        <img
          src={getTrackCoverUrl(tr.track_id, 512)}
          alt={tr.album}
          onerror={() => (coverBroken = true)}
        />
      {:else}
        <div class="ins-fallback" aria-hidden="true">
          <div class="mini-vinyl"></div>
        </div>
      {/if}
    </div>

    <div class="ins-meta">
      <h3 title={tr.title}>{tr.title}</h3>
      <p class="ins-artist" title={tr.artist}>{tr.artist}</p>
      <p class="ins-album" title={tr.album}>{tr.album}</p>
    </div>

    <dl class="ins-specs">
      <div>
        <dt>Formato</dt>
        <dd class="mono">{fileExt(tr.file_path)}</dd>
      </div>
      <div>
        <dt>Duración</dt>
        <dd class="mono">{fmtMs(tr.duration_ms)}</dd>
      </div>
      <div>
        <dt>Cola</dt>
        <dd class="mono">{snapshot.queue_index + 1} / {snapshot.queue_len}</dd>
      </div>
      <div>
        <dt>ReplayGain</dt>
        <dd class="mono">{snapshot.replay_gain_mode.toUpperCase()}</dd>
      </div>
    </dl>

    <div class="ins-actions">
      <button
        type="button"
        class="secondary sm"
        onclick={() => onOpenInEditor([tr.file_path])}
      >
        <Icon name="edit" size={13} />
        Editar etiquetas
      </button>
    </div>
  {:else}
    <div class="ins-empty">
      <span class="ins-empty-icon"><Icon name="disc" size={26} /></span>
      <p>Nada en reproducción</p>
      <span class="ins-empty-sub">Pulsa cualquier álbum o pista para ver su información aquí.</span>
    </div>
  {/if}
</aside>

<style>
  .inspector {
    width: 272px;
    background: linear-gradient(180deg, #171310 0%, #120f0c 100%);
    border-left: 1px solid var(--border-subtle);
    padding: 0.9rem 0.9rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
    overflow-y: auto;
    min-height: 0;
  }

  .inspector-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .close-btn {
    width: 26px;
    height: 26px;
    padding: 0;
    border-radius: 999px;
    background: transparent;
    border: 0;
    color: var(--text-muted);
  }

  .close-btn:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .ins-cover {
    width: 100%;
    aspect-ratio: 1 / 1;
    border-radius: 10px;
    overflow: hidden;
    background: var(--bg-surface);
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.45);
  }

  .ins-cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .ins-fallback {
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
  }

  .ins-meta h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.15rem;
    font-weight: 600;
    line-height: 1.2;
  }

  .ins-artist {
    margin: 0.25rem 0 0;
    font-size: 0.85rem;
    font-weight: 500;
    color: var(--accent);
  }

  .ins-album {
    margin: 0.14rem 0 0;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  .ins-specs {
    margin: 0;
    padding: 0.7rem 0.75rem;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.65rem 0.5rem;
  }

  .ins-specs dt {
    font-size: 0.6rem;
    font-weight: 700;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .ins-specs dd {
    margin: 0.14rem 0 0;
    font-size: 0.76rem;
    color: var(--text-primary);
  }

  .ins-actions {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .sm {
    width: 100%;
    padding: 0.4rem 0.65rem;
    font-size: 0.76rem;
  }

  .ins-empty {
    margin: auto 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 0.35rem;
    color: var(--text-muted);
    padding: 1.5rem 0.5rem;
  }

  .ins-empty-icon {
    opacity: 0.5;
    color: var(--accent);
    margin-bottom: 0.25rem;
  }

  .ins-empty p {
    margin: 0;
    font-size: 0.86rem;
    color: var(--text-secondary);
    font-weight: 500;
  }

  .ins-empty-sub {
    font-size: 0.74rem;
    line-height: 1.4;
  }
</style>
