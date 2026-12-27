import type { Component } from "svelte";
import type { SettingsSection } from "../../lib/state/ui.svelte";
import AboutSection from "./AboutSection.svelte";
import AccessSection from "./AccessSection.svelte";
import AppearanceSection from "./AppearanceSection.svelte";
import HelpSection from "./HelpSection.svelte";
import ProgramsSection from "./ProgramsSection.svelte";
import ProvidersSection from "./ProvidersSection.svelte";
import ShortcutsSection from "./ShortcutsSection.svelte";

/** The sections of the settings in their order. One without a view fails the type check. */
export const SETTINGS_SECTIONS: Record<SettingsSection, { label: string; view: Component }> = {
  appearance: { label: "Appearance", view: AppearanceSection },
  access: { label: "Access grants", view: AccessSection },
  providers: { label: "Providers", view: ProvidersSection },
  programs: { label: "Programs", view: ProgramsSection },
  shortcuts: { label: "Shortcuts", view: ShortcutsSection },
  help: { label: "Help", view: HelpSection },
  about: { label: "About", view: AboutSection },
};
