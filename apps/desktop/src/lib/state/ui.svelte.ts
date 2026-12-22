export type RailView = "threads" | "explorer" | "saved";
export type SettingsSection = "appearance" | "access" | "providers" | "about";

/** Window chrome state that is not data from the service. */
export class UiState {
  paletteOpen = $state(false);
  settingsOpen = $state(false);
  settingsSection = $state<SettingsSection>("appearance");
  railView = $state<RailView>("threads");
  /** A collapsed pane shown over the work instead of beside it. */
  overlay = $state<"rail" | "agent" | null>(null);
  /** Bumped to move focus into the composer. */
  composerFocus = $state(0);
  explorerConnectionId = $state<string | null>(null);

  openSettings(section: SettingsSection = "appearance"): void {
    this.settingsSection = section;
    this.settingsOpen = true;
  }
}
