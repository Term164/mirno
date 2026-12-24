import { FocusSignal } from "../focus.svelte";

export type RailView = "threads" | "explorer" | "saved" | "changes";
export type SettingsSection =
  "appearance" | "access" | "providers" | "programs" | "shortcuts" | "about";

/** Window chrome state that is not data from the service. */
export class UiState {
  paletteOpen = $state(false);
  settingsOpen = $state(false);
  /** The list of all open tabs, at the end of the tab strip. */
  tabListOpen = $state(false);
  settingsSection = $state<SettingsSection>("appearance");
  railView = $state<RailView>("threads");
  /** A collapsed pane shown over the work instead of beside it. */
  overlay = $state<"rail" | "agent" | null>(null);
  /** Asks the composer to take focus. */
  readonly composerFocus = new FocusSignal();
  explorerConnectionId = $state<string | null>(null);

  openSettings(section: SettingsSection = "appearance"): void {
    this.settingsSection = section;
    this.settingsOpen = true;
  }
}
