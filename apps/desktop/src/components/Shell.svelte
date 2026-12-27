<script lang="ts">
  import { defaults, type MenuAction } from "@mirno/contracts";
  import { Tooltip } from "bits-ui";
  import { onMount, tick, untrack } from "svelte";
  import { provideUi, useApp } from "../context";
  import { announcer } from "../lib/announce.svelte";
  import { AGENT_RANGE, RAIL_RANGE, maxPaneWidth } from "../lib/layout";
  import { prefs } from "../lib/prefs.svelte";
  import { Commands, provideCommands } from "../lib/commands/commands.svelte";
  import type { CommandName } from "../lib/commands/commands";
  import { UiState } from "../lib/state/ui.svelte";
  import AgentPane from "./AgentPane.svelte";
  import Center from "./Center.svelte";
  import CommandPalette from "./CommandPalette.svelte";
  import ProgramRequests from "./ProgramRequests.svelte";
  import Rail from "./Rail.svelte";
  import SettingsDialog from "./SettingsDialog.svelte";
  import Splitter from "./Splitter.svelte";
  import StatusBar from "./StatusBar.svelte";
  import Welcome from "./welcome/Welcome.svelte";

  const app = useApp();
  const ui = new UiState(app);
  const { layout } = ui;
  provideUi(ui);

  const commands = new Commands({
    get activeQuery() {
      return app.tabs.activeQuery;
    },
    connectionName: (tab) => app.connection(tab.connectionId)?.name ?? "",
    runBlockReason: (tab) => app.runner.blockReason(tab),
    get hasTab() {
      return app.tabs.active !== null;
    },
    run: (tab) => app.runner.run(tab),
    cancel: (tab) => app.runner.cancel(tab),
    proposeChange: (tab) => app.proposals.propose(tab),
    newTab: async () => void (await app.queries.newQueryTab()),
    closeTab: async () => {
      const id = app.tabs.activeId;
      if (id) await app.queries.closeTab(id);
    },
    get hasClosedTab() {
      return app.workspace.reopenable.length > 0;
    },
    reopenTab: () => app.queries.reopenTab(),
    showTabs: () => {
      app.tabs.show();
      ui.tabListOpen = true;
    },
    addConnection: () => app.openSetup({ projectId: app.addTarget }),
    newThread: () => newThread(),
    askAgent: () => {
      layout.show("agent");
      ui.composerFocus.request();
    },
    get hasProvider() {
      return app.providers.list.length > 0;
    },
    chooseModel: () => {
      layout.show("agent");
      ui.modelPickerOpen = true;
    },
    get accessWaits() {
      return app.access.next !== null;
    },
    answerAccess: () => answerAccess(),
    hideTabs: () => {
      app.tabs.hide();
      layout.closeOverlay();
      ui.composerFocus.request();
    },
    attachActiveTab: () => attachCurrent(),
    togglePane: (pane) => (pane === "agent" ? toggleAgent() : layout.toggle(pane)),
    togglePalette: () => (ui.paletteOpen = !ui.paletteOpen),
    showRailView: (view) => {
      ui.railView = view;
      layout.show("rail");
    },
    openSettings: (section) => ui.openSettings(section),
    checkForUpdate: () => app.help.check(),
    get hasReleases() {
      return app.help.publicPages;
    },
    closeOverlay: () => layout.closeOverlay(),
    modalOpen: () =>
      document.querySelector("[role='dialog'], [role='menu'], [role='listbox']") !== null,
  });
  provideCommands(commands);

  const { topBarPx, statusBarPx } = defaults.layout;
  const { home, panes, overlay, width } = $derived(layout);
  $effect.pre(() => {
    void layout.home;
    untrack(() => layout.settle());
  });

  /** What the menu bar of the system asks for is a command like any other. */
  const MENU: Record<MenuAction, CommandName> = {
    checkForUpdate: "checkForUpdate",
    reportProblem: "reportProblem",
    showShortcuts: "openShortcuts",
  };

  /** Shows the pane. Where the conversation has the window it is there already. */
  function toggleAgent(): void {
    if (home) ui.composerFocus.request();
    else layout.toggle("agent");
  }

  async function newThread(): Promise<void> {
    layout.show("agent");
    ui.railView = "threads";
    await app.threads.list.create();
    ui.composerFocus.request();
  }

  /** The card may be on the screen already, also in a tab. Otherwise its conversation is shown. */
  async function answerAccess(): Promise<void> {
    const card = app.access.next;
    if (!card) return;
    ui.answering = card.request.id;
    await tick();
    if (ui.answering === null || card.threadId === null) return;
    await app.selectProject(card.request.target.projectId);
    layout.show("agent");
    await app.threads.conversations.open(card.threadId);
  }

  function attachCurrent(): void {
    const tab = app.tabs.activeQuery;
    if (!tab) return;
    app.threads.composer.attach(tab.artifactId);
    layout.show("agent");
    ui.composerFocus.request();
    announcer.say(`Attached ${tab.title} to the message. Nothing has been sent.`);
  }

  onMount(() => {
    layout.width = window.innerWidth;
    return app.attachWindow({
      showWork: () => void layout.closeOverlay(),
      menu: (action) => void commands.get(MENU[action]).run(),
    });
  });
</script>

<svelte:window
  onkeydown={(event) => {
    // The welcome covers all that a shortcut would act on.
    if (!app.welcome.step) commands.handleKey(event);
  }}
  onresize={() => (layout.width = window.innerWidth)}
/>

<Tooltip.Provider
  delayDuration={defaults.tooltip.delayMs}
  skipDelayDuration={defaults.tooltip.skipDelayMs}
>
  <div
    class="shell"
    inert={app.welcome.step !== null}
    style:--top-h="{topBarPx}px"
    style:--status-h="{statusBarPx}px"
  >
    <div class="panes">
      {#if panes.railDocked}
        <aside class="rail" style:width="{panes.railPx}px" aria-label="Project">
          <Rail docked onToggle={() => layout.toggle("rail")} />
          <Splitter
            pane="rail"
            label="Resize project pane"
            value={panes.railPx}
            min={RAIL_RANGE.min}
            max={maxPaneWidth("rail", width, panes)}
            position={panes.railPx}
            onChange={(next) => layout.resize("rail", next)}
          />
        </aside>
      {/if}
      {#if !home}
        <main class="center" style:width="{panes.centerPx}px" aria-label="Workspace">
          <Center
            railDocked={panes.railDocked}
            agentDocked={panes.agentDocked}
            railOpen={overlay === "rail"}
            agentOpen={overlay === "agent"}
          />
        </main>
      {/if}
      {#if home || panes.agentDocked}
        <!-- One element in both places, so that nothing typed or scrolled to is lost on the way. -->
        <div
          class={["agent", !home && "beside"]}
          role={home ? "main" : "complementary"}
          style:width="{home ? panes.centerPx : panes.agentPx}px"
          aria-label="Agent"
        >
          <AgentPane
            place={home ? "window" : "docked"}
            railDocked={panes.railDocked}
            railOpen={overlay === "rail"}
            onToggle={() => toggleAgent()}
          />
          {#if !home}
            <Splitter
              pane="agent"
              label="Resize agent pane"
              value={panes.agentPx}
              min={AGENT_RANGE.min}
              max={maxPaneWidth("agent", width, panes)}
              position={width - panes.agentPx}
              onChange={(next) => layout.resize("agent", next)}
            />
          {/if}
        </div>
      {/if}

      {#if overlay === "rail"}
        <button
          type="button"
          class="scrim"
          aria-label="Close project pane"
          tabindex="-1"
          onclick={() => layout.closeOverlay()}
        ></button>
        <aside
          class="overlay left"
          style:width="{Math.min(prefs.layout.railPx, width - defaults.layout.overlayMarginPx)}px"
          aria-label="Project"
        >
          <Rail docked={false} onToggle={() => layout.closeOverlay()} />
        </aside>
      {/if}
      {#if overlay === "agent"}
        <button
          type="button"
          class="scrim"
          aria-label="Close agent pane"
          tabindex="-1"
          onclick={() => layout.closeOverlay()}
        ></button>
        <aside
          class="overlay right"
          style:width="{Math.min(prefs.layout.agentPx, width - defaults.layout.overlayMarginPx)}px"
          aria-label="Agent"
        >
          <AgentPane place="overlay" onToggle={() => layout.closeOverlay()} />
        </aside>
      {/if}
      <ProgramRequests />
    </div>
    <div class="status"><StatusBar /></div>
  </div>

  {#if app.welcome.step}<Welcome step={app.welcome.step} />{/if}
  <CommandPalette />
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
  }
  .agent.beside {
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
    z-index: var(--mirno-z-scrim);
    border: 0;
    background: transparent;
    cursor: default;
  }
  .overlay {
    position: absolute;
    top: var(--top-h);
    bottom: 0;
    z-index: var(--mirno-z-drawer);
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
