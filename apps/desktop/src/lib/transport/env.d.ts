/// <reference types="vite/client" />

/** Set by `pnpm dev:web` for the development bridge only. */
interface ImportMetaEnv {
  readonly VITE_MIRNO_BRIDGE_URL?: string;
  readonly VITE_MIRNO_BRIDGE_TOKEN?: string;
}
