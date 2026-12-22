<script lang="ts">
  import { PanelLeftClose, Plus, Settings, X } from "@lucide/svelte";
  import { Wordmark, StateNotice } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import type { RailView } from "../lib/state/ui.svelte";
  import Explorer from "./Explorer.svelte";
  import IconButton from "./IconButton.svelte";
  import ProjectPicker from "./ProjectPicker.svelte";
  import SavedList from "./SavedList.svelte";
  import StorageNotice from "./StorageNotice.svelte";
  import ThreadList from "./ThreadList.svelte";

  interface Props {
    docked: boolean;
    onToggle: () => void;
  }

  let { docked, onToggle }: Props = $props();

  const app = useApp();
  const ui = useUi();
  const commands = useCommands();
  const newThread = $derived(commands.get("newThread"));

  const views: { id: RailView; label: string }[] = [
    { id: "threads", label: "Threads" },
    { id: "explorer", label: "Explorer" },
    { id: "saved", label: "Saved" },
  ];

  function onKey(event: KeyboardEvent, index: number): void {
    const next =
      event.key === "ArrowRight" ? index + 1 : event.key === "ArrowLeft" ? index - 1 : null;
    if (next === null) return;
    event.preventDefault();
    const target = views[(next + views.length) % views.length];
    if (target) {
      ui.railView = target.id;
      queueMicrotask(() => document.getElementById(`rail-tab-${target.id}`)?.focus());
    }
  }
</script>

<div class="rail">
  <header class="head">
    <Wordmark size={20} />
    <span class="grow"></span>
    <IconButton
      icon={docked ? PanelLeftClose : X}
      label={docked ? "Collapse project pane" : "Close project pane"}
      shortcut={commands.get("toggleRail").shortcutLabel ?? undefined}
      onclick={onToggle}
    />
  </header>

  <div class="project">
    <ProjectPicker />
  </div>

  <div class="new">
    <button type="button" class="new-thread" onclick={() => void newThread.run()}>
      <Plus size={16} aria-hidden="true" />
      New thread
      <span class="kbd">{newThread.shortcutLabel}</span>
    </button>
  </div>

  <div class="switcher" role="tablist" aria-label="Rail view">
    {#each views as view, index (view.id)}
      <button
        id="rail-tab-{view.id}"
        type="button"
        role="tab"
        class="tab"
        aria-selected={ui.railView === view.id}
        aria-controls="rail-panel"
        tabindex={ui.railView === view.id ? 0 : -1}
        onclick={() => (ui.railView = view.id)}
        onkeydown={(e) => onKey(e, index)}
      >
        {view.label}
      </button>
    {/each}
  </div>

  <div id="rail-panel" class="panel" role="tabpanel" aria-labelledby="rail-tab-{ui.railView}">
    {#if app.railError}
      <div class="error">
        <StateNotice
          tone="production"
          title="That did not work"
          body={app.railError.message}
          live="alert"
          compact
          actions={[{ label: "Dismiss", onclick: () => (app.railError = null) }]}
        />
      </div>
    {/if}
    <StorageNotice
      storage={app.contentStorage}
      onDismiss={() => (app.contentStorage = { kind: "kept" })}
    />
    {#if ui.railView === "threads"}
      <ThreadList />
    {:else if ui.railView === "explorer"}
      <Explorer />
    {:else}
      <SavedList />
    {/if}
  </div>

  <footer class="foot">
    <button type="button" class="settings" onclick={() => void commands.get("openSettings").run()}>
      <Settings size={16} aria-hidden="true" />
      Settings
    </button>
  </footer>
</div>

<style>
  .rail {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
    background: var(--mirno-rail);
  }
  .head {
    display: flex;
    align-items: center;
    height: var(--top-h, 44px);
    flex: none;
    padding: 0 8px 0 16px;
    border-bottom: 1px solid var(--mirno-rule);
  }
  .grow {
    flex: 1;
  }
  .project {
    padding: 12px 8px 4px 8px;
  }
  .new {
    padding: 4px 8px 8px;
  }
  .new-thread {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 28px;
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font-weight: 500;
    transition: background var(--mirno-duration-hover);
  }
  .new-thread:hover {
    background: var(--mirno-hover);
  }
  .kbd {
    margin-left: auto;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  .switcher {
    display: flex;
    gap: 4px;
    margin: 4px 8px 0;
    border-bottom: 1px solid var(--mirno-rule);
  }
  .tab {
    min-height: 28px;
    padding: 0 8px;
    border: 0;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--mirno-muted);
    font-weight: 600;
  }
  .tab:hover {
    color: var(--mirno-ink);
  }
  .tab[aria-selected="true"] {
    color: var(--mirno-ink);
    border-bottom-color: var(--mirno-accent);
  }
  .panel {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 8px;
  }
  .error {
    margin-bottom: 8px;
  }
  .foot {
    flex: none;
    padding: 4px 8px 8px;
    border-top: 1px solid var(--mirno-rule);
  }
  .settings {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 28px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
  }
  .settings:hover {
    background: var(--mirno-hover);
    color: var(--mirno-ink);
  }
</style>
