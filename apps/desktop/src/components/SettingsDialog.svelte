<script lang="ts">
  import { X } from "@lucide/svelte";
  import { roving } from "@mirno/views";
  import { Dialog } from "bits-ui";
  import ModalDialog from "./ModalDialog.svelte";
  import { useUi } from "../context";
  import AboutSection from "./settings/AboutSection.svelte";
  import AccessSection from "./settings/AccessSection.svelte";
  import AppearanceSection from "./settings/AppearanceSection.svelte";
  import HelpSection from "./settings/HelpSection.svelte";
  import ProgramsSection from "./settings/ProgramsSection.svelte";
  import ProvidersSection from "./settings/ProvidersSection.svelte";
  import ShortcutsSection from "./settings/ShortcutsSection.svelte";
  import type { SettingsSection } from "../lib/state/ui.svelte";

  const ui = useUi();

  const sections: { id: SettingsSection; label: string }[] = [
    { id: "appearance", label: "Appearance" },
    { id: "access", label: "Access grants" },
    { id: "providers", label: "Providers" },
    { id: "programs", label: "Programs" },
    { id: "shortcuts", label: "Shortcuts" },
    { id: "help", label: "Help" },
    { id: "about", label: "About" },
  ];
</script>

<ModalDialog bind:open={ui.settingsOpen} class="settings-dialog" described={false}>
  <header>
    <Dialog.Title class="title">Settings</Dialog.Title>
    <Dialog.Close class="close" aria-label="Close settings">
      <X size={16} aria-hidden="true" />
    </Dialog.Close>
  </header>
  <div class="body">
    <nav
      aria-label="Settings sections"
      {@attach roving({
        orientation: "vertical",
        wrap: true,
        selector: "button",
        onMove: (index) => {
          const target = sections[index];
          if (target) ui.settingsSection = target.id;
        },
      })}
    >
      {#each sections as section (section.id)}
        <button
          id="settings-nav-{section.id}"
          type="button"
          aria-current={ui.settingsSection === section.id ? "page" : undefined}
          class={ui.settingsSection === section.id ? "active" : undefined}
          onclick={() => (ui.settingsSection = section.id)}
        >
          {section.label}
        </button>
      {/each}
    </nav>

    <!-- svelte-ignore a11y_no_noninteractive_tabindex (a section without a control, such as the shortcuts, is still scrolled with the keyboard) -->
    <div
      class="panel"
      role="region"
      tabindex="0"
      aria-labelledby="settings-nav-{ui.settingsSection}"
    >
      {#if ui.settingsSection === "appearance"}
        <AppearanceSection />
      {:else if ui.settingsSection === "access"}
        <AccessSection />
      {:else if ui.settingsSection === "providers"}
        <ProvidersSection />
      {:else if ui.settingsSection === "programs"}
        <ProgramsSection />
      {:else if ui.settingsSection === "shortcuts"}
        <ShortcutsSection />
      {:else if ui.settingsSection === "help"}
        <HelpSection />
      {:else}
        <AboutSection />
      {/if}
    </div>
  </div>
</ModalDialog>

<style>
  :global(.settings-dialog) {
    --modal-width: 720px;
    --modal-top: 10vh;
    /* One height for every section, so the dialog does not jump when the section changes. */
    height: min(78vh, 600px);
    display: flex;
    flex-direction: column;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 8px 8px 20px;
    border-bottom: 1px solid var(--mirno-rule);
  }
  /* Only the dialog's own title. A notice in a section has a title too. */
  :global(.settings-dialog > header > .title) {
    font-size: var(--mirno-text-heading);
    font-weight: 700;
  }
  :global(.settings-dialog .close) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--mirno-row-height);
    height: var(--mirno-row-height);
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
  }
  :global(.settings-dialog .close:hover) {
    background: var(--mirno-hover);
  }
  .body {
    display: flex;
    min-height: 0;
    flex: 1;
  }
  nav {
    display: flex;
    flex-direction: column;
    width: 160px;
    flex: none;
    padding: 8px;
    border-right: 1px solid var(--mirno-rule);
  }
  nav button {
    min-height: var(--mirno-row-height);
    padding: 0 8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    text-align: left;
    color: var(--mirno-muted);
  }
  nav button:hover {
    background: var(--mirno-hover);
  }
  nav button.active {
    background: var(--mirno-selected);
    color: var(--mirno-ink);
    font-weight: 600;
  }
  .panel {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 16px 20px;
    display: grid;
    gap: 12px;
    align-content: start;
  }
</style>
