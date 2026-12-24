/// <reference types="vite/client" />
/// <reference types="svelte" />

interface ImportMetaEnv {
  /** URL base HTTP del daemon Soulcrate (por defecto http://127.0.0.1:8787). */
  readonly VITE_DAEMON_HTTP?: string;
}

declare module "*.svelte" {
  import type { Component } from "svelte";

  const component: Component;
  export default component;
}
