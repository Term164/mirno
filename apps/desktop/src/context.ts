import { getContext, setContext } from "svelte";
import type { AppState } from "./lib/state/app.svelte";
import type { UiState } from "./lib/state/ui.svelte";

const KEY = Symbol("mirno.app");

export function provideApp(app: AppState): void {
  setContext(KEY, app);
}

export function useApp(): AppState {
  const app = getContext<AppState | undefined>(KEY);
  if (!app) throw new Error("The app state is not available here.");
  return app;
}

const UI_KEY = Symbol("mirno.ui");

export function provideUi(ui: UiState): void {
  setContext(UI_KEY, ui);
}

export function useUi(): UiState {
  const ui = getContext<UiState | undefined>(UI_KEY);
  if (!ui) throw new Error("The window state is not available here.");
  return ui;
}
