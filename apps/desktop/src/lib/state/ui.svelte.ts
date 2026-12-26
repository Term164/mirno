import type { AccessRequestId } from "@mirno/contracts";
import { FocusSignal } from "../focus.svelte";
import { WindowLayout } from "./window-layout.svelte";

export type RailView = "threads" | "explorer" | "saved" | "changes";
export type SettingsSection =
  "appearance" | "access" | "providers" | "programs" | "shortcuts" | "help" | "about";

/** Window chrome state that is not data from the service. */
export class UiState {
  readonly layout: WindowLayout;
  paletteOpen = $state(false);
  settingsOpen = $state(false);
  /** The list of all open tabs, at the end of the tab strip. */
  tabListOpen = $state(false);
  /** The list of agents and models, at the message field. */
  modelPickerOpen = $state(false);
  settingsSection = $state<SettingsSection>("appearance");
  #railView = $state<RailView | null>(null);
  /** Asks the composer to take focus. */
  readonly composerFocus = new FocusSignal();
  /** The request for access whose buttons take the focus, once its card is there. */
  answering = $state<AccessRequestId | null>(null);

  constructor(host: ConstructorParameters<typeof WindowLayout>[0]) {
    this.layout = new WindowLayout(host);
  }

  /** Until the person picks a list: the threads, or the tables where there is no agent to ask. */
  get railView(): RailView {
    return this.#railView ?? (this.layout.agentUsable ? "threads" : "explorer");
  }

  set railView(view: RailView) {
    this.#railView = view;
  }

  openSettings(section: SettingsSection = "appearance"): void {
    this.settingsSection = section;
    this.settingsOpen = true;
  }
}
