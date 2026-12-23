import { getContext, setContext } from "svelte";
import type { SetupState } from "./state.svelte";

const KEY = Symbol("mirno.setup");

export function provideSetup(state: SetupState): void {
  setContext(KEY, state);
}

export function useSetup(): SetupState {
  const state = getContext<SetupState | undefined>(KEY);
  if (!state) throw new Error("The setup state is not available here.");
  return state;
}
