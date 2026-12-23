/// <reference types="vite/client" />

/** Set by `pnpm dev:web` (or by the e2e build) for the development bridge only. */
interface ImportMetaEnv {
  readonly VITE_MIRNO_BRIDGE_URL?: string;
  readonly VITE_MIRNO_BRIDGE_TOKEN?: string;
}
