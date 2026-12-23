<script lang="ts">
  import { getAlbumCoverUrl } from "../api";
  import {
    getAlbumCoverVersion,
    isAlbumCoverBroken,
    markAlbumCoverBroken,
  } from "../stores/covers.svelte";

  interface Props {
    albumId: string;
    alt?: string;
    size?: number;
    lazy?: boolean;
    autoFetch?: boolean;
  }

  let { albumId, alt = "", size = 400, lazy = true, autoFetch = true }: Props = $props();

  const THEMES: Array<[string, string]> = [
    ["#3e3328", "#1d1813"],
    ["#2f3a34", "#151a17"],
    ["#3a303a", "#19151a"],
    ["#3f3827", "#1a1710"],
    ["#2c3844", "#13181d"],
    ["#42312a", "#1c1411"],
  ];

  function themeFor(seed: string): string {
    let hash = 0;
    for (let i = 0; i < seed.length; i++) {
      hash = (hash * 31 + seed.charCodeAt(i)) >>> 0;
    }
    const [from, to] = THEMES[hash % THEMES.length];
    return `background: radial-gradient(circle at 30% 20%, ${from}, ${to});`;
  }

  const broken = $derived(isAlbumCoverBroken(albumId));
  const version = $derived(getAlbumCoverVersion(albumId));
</script>

{#if !broken}
  <img
    class="sc-cover-img"
    src={getAlbumCoverUrl(albumId, size, version)}
    {alt}
    loading={lazy ? "lazy" : "eager"}
    onerror={() => markAlbumCoverBroken(albumId, autoFetch)}
  />
{:else}
  <div class="sc-cover-vinyl" style={themeFor(albumId)} aria-hidden="true">
    <div class="sc-vinyl-disc"></div>
  </div>
{/if}

<style>
  .sc-cover-img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .sc-cover-vinyl {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.05);
  }

  .sc-vinyl-disc {
    width: 60%;
    height: 60%;
    border-radius: 50%;
    background: radial-gradient(
      circle,
      #c9a06a 0 12%,
      #1b1712 13% 22%,
      rgba(255, 255, 255, 0.08) 23% 24.5%,
      #120f0c 25% 42%,
      rgba(255, 255, 255, 0.04) 43% 44%,
      #14110d 45% 100%
    );
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.5);
    opacity: 0.92;
  }
</style>
