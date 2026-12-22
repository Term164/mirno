<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { Tooltip } from "bits-ui";
  import { onMount } from "svelte";
  import { provideUi, useApp } from "../context";
  import { announcer } from "../lib/announce.svelte";
  import { AGENT_RANGE, RAIL_RANGE, computeLayout, maxPaneWidth, resizePane } from "../lib/layout";
  import { prefs } from "../lib/prefs.svelte";
  import { matchesShortcut, shortcut } from "../lib/shortcuts";
  import { UiState } from "../lib/state/ui.svelte";
  import AgentPane from "./AgentPane.svelte";
  import Center from "./Center.svelte";
  import CommandPalette from "./CommandPalette.svelte";
  import Rail from "./Rail.svelte";
  import SettingsDialog from "./SettingsDialog.svelte";
  import Splitter from "./Splitter.svelte";
  import StatusBar from "./StatusBar.svelte";

  const app = useApp();
  const ui = new UiState();
  provideUi(ui);

  const { topBarPx, statusBarPx } = defaults.layout;
  let width = $state(typeof window === "undefined" ? 1440 : window.innerWidth);

  const layout = $derived(computeLayout(width, prefs.layout));

  function toggle(which: "rail" | "agent"): void {
    const docked = which === "rail" ? layout.railDocked : layout.agentDocked;
    const key = which === "rail" ? "railOpen" : "agentOpen";
    if (docked) {
      prefs.setLayout({ ...prefs.layout, [key]: false });
      ui.overlay = null;
      return;
    }
    const trial = computeLayout(width, { ...prefs.layout, [key]: true });
    const fits = which === "rail" ? trial.railDocked : trial.agentDocked;
    if (fits) {
      prefs.setLayout({ ...prefs.layout, [key]: true });
      ui.overlay = null;
    } else {
      ui.overlay = ui.overlay === which ? null : which;
    }
  }

  function resize(which: "rail" | "agent", next: number): void {
    prefs.setLayout(resizePane(prefs.layout, which, next, width, layout));
  }

  function showAgent(): void {
    if (!layout.agentDocked && ui.overlay !== "agent") toggle("agent");
  }

  function onKeyDown(event: KeyboardEvent): void {
    if (matchesShortcut(event, shortcut("commandPalette"))) {
      event.preventDefault();
      ui.paletteOpen = !ui.paletteOpen;
    } else if (matchesShortcut(event, shortcut("toggleRail"))) {
      event.preventDefault();
      toggle("rail");
    } else if (matchesShortcut(event, shortcut("toggleAgent"))) {
      event.preventDefault();
      toggle("agent");
    } else if (matchesShortcut(event, shortcut("newThread"))) {
      event.preventDefault();
      void newThread();
    } else if (matchesShortcut(event, shortcut("attachSelection"))) {
      event.preventDefault();
      attachCurrent();
    } else if (matchesShortcut(event, shortcut("cancelQuery"))) {
      if (event.defaultPrevented) return;
      if (ui.overlay) {
        ui.overlay = null;
        return;
      }
      if (document.querySelector("[role='dialog'], [role='menu'], [role='listbox']")) return;
      const tab = app.tabs.activeQuery;
      if (tab?.running) {
        event.preventDefault();
        void app.runner.cancel(tab);
      }
    }
  }

  async function newThread(): Promise<void> {
    showAgent();
    ui.railView = "threads";
    await app.threads.newThread();
    ui.composerFocus += 1;
  }

  function attachCurrent(): void {
    const tab = app.tabs.activeQuery;
    if (!tab) return;
    app.threads.attach(tab.artifactId);
    showAgent();
    ui.composerFocus += 1;
    announcer.say(`Attached ${tab.title} to the message. Nothing has been sent.`);
  }

  onMount(() => {
    const onResize = () => (width = window.innerWidth);
    window.addEventListener("resize", onResize);
    onResize();
    return () => window.removeEventListener("resize", onResize);
  });

  const overlayRail = $derived(ui.overlay === "rail" && !layout.railDocked);
  const overlayAgent = $derived(ui.overlay === "agent" && !layout.agentDocked);
</script>

<svelte:window onkeydown={onKeyDown} />

<Tooltip.Provider delayDuration={400} skipDelayDuration={200}>
  <div class="shell" style:--top-h="{topBarPx}px" style:--status-h="{statusBarPx}px">
    <div class="panes">
      {#if layout.railDocked}
        <aside class="rail" style:width="{layout.railPx}px" aria-label="Project">
          <Rail docked onToggle={() => toggle("rail")} onNewThread={newThread} />
        </aside>
      {/if}
      <main class="center" style:width="{layout.centerPx}px" aria-label="Workspace">
        <Center
          railDocked={layout.railDocked}
          agentDocked={layout.agentDocked}
          railOpen={overlayRail}
          agentOpen={overlayAgent}
          onToggleRail={() => toggle("rail")}
          onToggleAgent={() => toggle("agent")}
          onNewThread={newThread}
        />
      </main>
      {#if layout.agentDocked}
        <aside class="agent" style:width="{layout.agentPx}px" aria-label="Agent">
          <AgentPane docked onToggle={() => toggle("agent")} />
        </aside>
      {/if}

      {#if layout.railDocked}
        <Splitter
          pane="rail"
          label="Resize project pane"
          value={layout.railPx}
          min={RAIL_RANGE.min}
          max={maxPaneWidth("rail", width, layout)}
          position={layout.railPx}
          onChange={(next) => resize("rail", next)}
        />
      {/if}
      {#if layout.agentDocked}
        <Splitter
          pane="agent"
          label="Resize agent pane"
          value={layout.agentPx}
          min={AGENT_RANGE.min}
          max={maxPaneWidth("agent", width, layout)}
          position={width - layout.agentPx}
          onChange={(next) => resize("agent", next)}
        />
      {/if}

      {#if overlayRail}
        <button
          type="button"
          class="scrim"
          aria-label="Close project pane"
          tabindex="-1"
          onclick={() => (ui.overlay = null)}
        ></button>
        <aside
          class="overlay left"
          style:width="{Math.min(prefs.layout.railPx, width - 48)}px"
          aria-label="Project"
        >
          <Rail docked={false} onToggle={() => (ui.overlay = null)} onNewThread={newThread} />
        </aside>
      {/if}
      {#if overlayAgent}
        <button
          type="button"
          class="scrim"
          aria-label="Close agent pane"
          tabindex="-1"
          onclick={() => (ui.overlay = null)}
        ></button>
        <aside
          class="overlay right"
          style:width="{Math.min(prefs.layout.agentPx, width - 48)}px"
          aria-label="Agent"
        >
          <AgentPane docked={false} onToggle={() => (ui.overlay = null)} />
        </aside>
      {/if}
    </div>
    <div class="status"><StatusBar /></div>
  </div>

  <CommandPalette onNewThread={newThread} onAttach={attachCurrent} onToggle={toggle} />
  <SettingsDialog />

  <div class="mirno-sr-only" role="status" aria-live="polite">{announcer.polite}</div>
  <div class="mirno-sr-only" role="alert" aria-live="assertive">{announcer.assertive}</div>
</Tooltip.Provider>

<style>
  .shell {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--mirno-canvas);
  }
  .panes {
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
  }
  .rail {
    flex: none;
    min-width: 0;
    background: var(--mirno-rail);
    border-right: 1px solid var(--mirno-rule);
  }
  .center {
    flex: none;
    min-width: 0;
    background: var(--mirno-surface);
  }
  .agent {
    flex: none;
    min-width: 0;
    background: var(--mirno-surface);
    border-left: 1px solid var(--mirno-rule);
  }
  .status {
    flex: none;
    height: var(--status-h);
  }
  .scrim {
    position: absolute;
    left: 0;
    right: 0;
    top: var(--top-h);
    bottom: 0;
    z-index: 30;
    border: 0;
    background: transparent;
    cursor: default;
  }
  .overlay {
    position: absolute;
    top: var(--top-h);
    bottom: 0;
    z-index: 40;
    box-shadow: var(--mirno-shadow-float);
    background: var(--mirno-rail);
    animation: slide var(--mirno-duration-pane) var(--mirno-ease);
  }
  .overlay.left {
    left: 0;
    border-right: 1px solid var(--mirno-rule);
  }
  .overlay.right {
    right: 0;
    border-left: 1px solid var(--mirno-rule);
    background: var(--mirno-surface);
  }
  @keyframes slide {
    from {
      opacity: 0;
    }
  }
</style>
