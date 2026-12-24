import { FocusSignal } from "../focus.svelte";

export type RailView = "threads" | "explorer" | "saved" | "changes";
export type SettingsSection =
  "appearance" | "access" | "providers" | "programs" | "shortcuts" | "help" | "about";

/** Window chrome state that is not data from the service. */
export class UiState {
  paletteOpen = $state(false);
  settingsOpen = $state(false);
  /** The list of all open tabs, at the end of the tab strip. */
  tabListOpen = $state(false);
  settingsSection = $state<SettingsSection>("appearance");
  #railView = $state<RailView | null>(null);
  /** What the rail shows until the person picks a list. */
  railStart = $state<RailView>("threads");
  /** A collapsed pane shown over the work instead of beside it. */
  overlay = $state<"rail" | "agent" | null>(null);
  /** Whether the conversation can be seen now, in whichever place. */
  conversationShown = $state(false);
  /** Asks the composer to take focus. */
  readonly composerFocus = new FocusSignal();
  /** Asks for the conversation to be seen, beside whatever is open. */
  readonly conversation = new FocusSignal();
  explorerConnectionId = $state<string | null>(null);

  get railView(): RailView {
    return this.#railView ?? this.railStart;
  }

  set railView(view: RailView) {
    this.#railView = view;
  }

  openSettings(section: SettingsSection = "appearance"): void {
    this.settingsSection = section;
    this.settingsOpen = true;
  }
}
