<script lang="ts">
  import { onMount } from "svelte";
  import { getTrackCoverUrl, sendPlayerCommand } from "./api";
  import Icon from "./Icon.svelte";
  import type { PlayerSnapshot, ReplayGainMode } from "./types";

  interface Props {
    snapshot: PlayerSnapshot;
    inspectorOpen?: boolean;
    onToggleInspector?: () => void;
    onRefresh: () => void;
  }

  let { snapshot, inspectorOpen = false, onToggleInspector, onRefresh }: Props = $props();

  let displayPosMs = $state(0);
  let coverBroken = $state(false);
  let lastTrackId = $state<string | null>(null);

  $effect(() => {
    displayPosMs = snapshot.position_ms;
    const tid = snapshot.current_track?.track_id ?? null;
    if (tid !== lastTrackId) {
      lastTrackId = tid;
      coverBroken = false;
    }
  });

  onMount(() => {
    const id = setInterval(() => {
      if (snapshot.state === "playing" && snapshot.duration_ms > 0) {
        displayPosMs = Math.min(displayPosMs + 500, snapshot.duration_ms);
      }
    }, 500);
    return () => clearInterval(id);
  });

  const seekPct = $derived(
    snapshot.duration_ms > 0
      ? Math.min(100, Math.max(0, (displayPosMs / snapshot.duration_ms) * 100))
      : 0,
  );
  const volumePct = $derived(
    snapshot.muted ? 0 : Math.round(Math.min(1, Math.max(0, snapshot.volume)) * 100),
  );
  const rgLabel = $derived(
    snapshot.replay_gain_mode === "off"
      ? "Off"
      : snapshot.replay_gain_mode === "track"
        ? "Pista"
        : "Álbum",
  );

  function fmtMs(ms: number): string {
    const totalSec = Math.floor(Math.max(0, ms) / 1000);
    const m = Math.floor(totalSec / 60);
    const s = totalSec % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  }

  async function togglePlayPause() {
    if (snapshot.state === "playing") {
      await sendPlayerCommand({ action: "pause" });
    } else {
      await sendPlayerCommand({ action: "play" });
    }
    onRefresh();
  }

  async function cycleReplayGain() {
    const order: ReplayGainMode[] = ["off", "track", "album"];
    const next = order[(order.indexOf(snapshot.replay_gain_mode) + 1) % order.length];
    await sendPlayerCommand({ action: "set_replay_gain", mode: next });
    onRefresh();
  }
</script>

<footer class="player-bar">
  <div class="track-info">
    <div class="art" class:playing={snapshot.state === "playing"} aria-hidden="true">
      {#if snapshot.current_track && !coverBroken}
        <img
          src={getTrackCoverUrl(snapshot.current_track.track_id, 128)}
          alt={snapshot.current_track.album}
          onerror={() => (coverBroken = true)}
        />
      {:else}
        <Icon name="disc" size={20} />
      {/if}
    </div>
    {#if snapshot.current_track}
      <div class="meta">
        <div class="title">{snapshot.current_track.title}</div>
        <div class="sub">{snapshot.current_track.artist} · {snapshot.current_track.album}</div>
      </div>
    {:else}
      <div class="meta">
        <div class="title idle">Sin reproducción activa</div>
        <div class="sub">Elige un álbum en la biblioteca para empezar</div>
      </div>
    {/if}
  </div>

  <div class="transport-col">
    <div class="transport-btns">
      <button
        class="icon-btn"
        title="Anterior"
        aria-label="Anterior"
        onclick={() => {
          void sendPlayerCommand({ action: "previous" }).then(onRefresh);
        }}
      >
        <Icon name="prev" size={17} filled />
      </button>
      <button
        class="play-btn"
        title={snapshot.state === "playing" ? "Pausar" : "Reproducir"}
        aria-label={snapshot.state === "playing" ? "Pausar" : "Reproducir"}
        onclick={togglePlayPause}
      >
        <Icon name={snapshot.state === "playing" ? "pause" : "play"} size={15} filled />
      </button>
      <button
        class="icon-btn"
        title="Siguiente"
        aria-label="Siguiente"
        onclick={() => {
          void sendPlayerCommand({ action: "next" }).then(onRefresh);
        }}
      >
        <Icon name="next" size={17} filled />
      </button>
      <button
        class="icon-btn"
        title="Detener"
        aria-label="Detener"
        onclick={() => {
          void sendPlayerCommand({ action: "stop" }).then(onRefresh);
        }}
      >
        <Icon name="stop" size={13} filled />
      </button>
    </div>

    <div class="seek-row">
      <span class="time mono">{fmtMs(displayPosMs)}</span>
      <input
        class="slider seek-slider"
        style={`--pct: ${seekPct}%`}
        type="range"
        min="0"
        max={Math.max(1, snapshot.duration_ms)}
        value={displayPosMs}
        disabled={!snapshot.current_track}
        aria-label="Posición de reproducción"
        oninput={(e) => {
          displayPosMs = Number(e.currentTarget.value);
        }}
        onchange={(e) => {
          void sendPlayerCommand({
            action: "seek",
            position_ms: Number(e.currentTarget.value),
          }).then(onRefresh);
        }}
      />
      <span class="time mono">{fmtMs(snapshot.duration_ms)}</span>
    </div>
  </div>

  <div class="right-controls">
    {#if snapshot.queue_len > 0}
      <span class="badge queue-badge">{snapshot.queue_index + 1}/{snapshot.queue_len}</span>
    {/if}
    <button class="rg-btn" title="Modo ReplayGain" onclick={cycleReplayGain}>
      <span class="rg-label">RG</span>
      {rgLabel}
    </button>
    {#if onToggleInspector}
      <button
        type="button"
        class="icon-btn inspector-toggle"
        class:active={inspectorOpen}
        title={inspectorOpen ? "Ocultar panel de reproducción" : "Mostrar panel de reproducción"}
        aria-label={inspectorOpen ? "Ocultar panel de reproducción" : "Mostrar panel de reproducción"}
        onclick={onToggleInspector}
      >
        <Icon name="list" size={16} />
      </button>
    {/if}
    <div class="volume-group">
      <button
        class="icon-btn"
        title={snapshot.muted ? "Activar sonido" : "Silenciar"}
        aria-label={snapshot.muted ? "Activar sonido" : "Silenciar"}
        onclick={() => {
          void sendPlayerCommand({ action: "set_muted", muted: !snapshot.muted }).then(
            onRefresh,
          );
        }}
      >
        <Icon name={snapshot.muted ? "volume-x" : "volume"} size={18} />
      </button>
      <input
        class="slider vol-slider"
        style={`--pct: ${volumePct}%`}
        type="range"
        min="0"
        max="1"
        step="0.02"
        value={snapshot.volume}
        aria-label="Volumen"
        oninput={(e) => {
          void sendPlayerCommand({
            action: "set_volume",
            volume: Number(e.currentTarget.value),
          });
        }}
      />
    </div>
  </div>
</footer>

<style>
  .player-bar {
    grid-column: 1 / -1;
    display: grid;
    grid-template-columns: minmax(200px, 1fr) minmax(320px, 1.55fr) minmax(210px, 1fr);
    align-items: center;
    gap: 1.25rem;
    padding: 0 1.4rem;
    background: rgba(27, 23, 18, 0.94);
    backdrop-filter: blur(14px);
    border-top: 1px solid var(--border-subtle);
  }

  .track-info {
    display: flex;
    align-items: center;
    gap: 0.8rem;
    min-width: 0;
  }

  .art {
    width: 46px;
    height: 46px;
    border-radius: 7px;
    overflow: hidden;
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--accent);
    border: 1px solid var(--border-subtle);
    background:
      repeating-radial-gradient(
        circle at 50% 50%,
        rgba(241, 229, 211, 0.05) 0 1px,
        transparent 1px 4px
      ),
      linear-gradient(145deg, #2b241c, #191511);
    box-shadow: var(--shadow-sm);
  }

  .art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .art.playing :global(svg) {
    animation: spin 7s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .meta {
    min-width: 0;
  }

  .title {
    font-size: 0.87rem;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .title.idle {
    color: var(--text-secondary);
    font-weight: 500;
  }

  .sub {
    font-size: 0.74rem;
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-top: 0.1rem;
  }
  .transport-col {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.3rem;
    min-width: 0;
  }

  .transport-btns {
    display: flex;
    align-items: center;
    gap: 0.35rem;
  }

  .icon-btn {
    width: 32px;
    height: 32px;
    padding: 0;
    border-radius: 999px;
    background: transparent;
    border: 0;
    color: var(--text-secondary);
    transition:
      background 0.16s ease,
      color 0.16s ease;
  }

  .icon-btn:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .inspector-toggle.active {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .play-btn {
    width: 38px;
    height: 38px;
    padding: 0;
    border-radius: 50%;
    color: var(--accent-contrast);
    background: var(--accent);
    border: 0;
    box-shadow: 0 4px 14px rgba(201, 160, 106, 0.22);
    transition:
      background 0.16s ease,
      transform 0.12s ease,
      box-shadow 0.16s ease;
  }

  .play-btn:hover:not(:disabled) {
    background: var(--accent-hover);
    transform: scale(1.04);
    box-shadow: 0 6px 18px rgba(201, 160, 106, 0.28);
  }

  .play-btn:active:not(:disabled) {
    transform: scale(0.97);
  }

  .seek-row {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    width: 100%;
    max-width: 460px;
  }

  .time {
    font-size: 0.68rem;
    color: var(--text-muted);
    min-width: 38px;
    text-align: center;
    letter-spacing: 0.02em;
  }

  .slider {
    -webkit-appearance: none;
    appearance: none;
    height: 16px;
    padding: 0;
    border: 0;
    background: transparent;
    cursor: pointer;
    accent-color: var(--accent);
  }

  .slider:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .seek-slider {
    flex: 1;
    min-width: 0;
  }

  .slider::-webkit-slider-runnable-track {
    height: 4px;
    border-radius: 999px;
    background: linear-gradient(
      to right,
      var(--accent) 0 var(--pct, 0%),
      rgba(241, 229, 211, 0.14) var(--pct, 0%) 100%
    );
  }

  .slider::-webkit-slider-thumb {
    -webkit-appearance: none;
    appearance: none;
    width: 12px;
    height: 12px;
    margin-top: -4px;
    border-radius: 50%;
    background: var(--text-primary);
    border: 2px solid var(--accent);
    box-shadow: 0 2px 6px rgba(0, 0, 0, 0.45);
    transition: transform 0.12s ease;
  }

  .slider:hover::-webkit-slider-thumb {
    transform: scale(1.15);
  }

  .slider:disabled {
    cursor: default;
    opacity: 0.5;
  }

  .slider::-moz-range-track {
    height: 4px;
    border-radius: 999px;
    background: rgba(241, 229, 211, 0.14);
  }

  .slider::-moz-range-progress {
    height: 4px;
    border-radius: 999px;
    background: var(--accent);
  }

  .slider::-moz-range-thumb {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--text-primary);
    border: 2px solid var(--accent);
  }

  .right-controls {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.55rem;
    min-width: 0;
  }

  .queue-badge {
    flex-shrink: 0;
  }

  .rg-btn {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    color: var(--text-secondary);
    border-radius: 999px;
    padding: 0.28rem 0.65rem;
    font-size: 0.66rem;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    white-space: nowrap;
  }

  .rg-btn:hover:not(:disabled) {
    background: var(--bg-hover);
    border-color: var(--border-strong);
    color: var(--text-primary);
  }

  .rg-label {
    color: var(--accent);
    font-weight: 700;
  }

  .volume-group {
    display: flex;
    align-items: center;
    gap: 0.3rem;
    min-width: 0;
  }

  .vol-slider {
    width: 92px;
    flex-shrink: 1;
  }
</style>
