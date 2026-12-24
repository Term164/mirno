<script lang="ts">
  import { Plus, X } from "@lucide/svelte";
  import { tick } from "svelte";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { TargetIcon, presentTarget, roving } from "@mirno/views";
  import type { Tab } from "../lib/state/tabs.svelte";
  import IconButton from "./IconButton.svelte";
  import InlineRename from "./InlineRename.svelte";

  const app = useApp();
  const commands = useCommands();
  let renaming = $state<string | null>(null);
  let strip: HTMLElement;

  const label = (tab: Tab): string => tab.label(app.tabLookup);
  const connectionOf = (tab: Tab) => app.connection(tab.connectionOf(app.tabLookup));

  // The tab in use stays in view when there are more tabs than fit: all of it, with its close
  // button, and not only the name. Also after the window or a pane changed its width.
  $effect(() => {
    const id = app.tabs.activeId;
    if (!id) return;
    const show = (): void =>
      document
        .getElementById(`tab-${id}`)
        ?.closest(".tab")
        ?.scrollIntoView({ block: "nearest", inline: "nearest" });
    show();
    const watcher = new ResizeObserver(show);
    watcher.observe(strip);
    return () => watcher.disconnect();
  });

  function onKey(event: KeyboardEvent, index: number): void {
    const current = app.tabs.tabs[index];
    if (!current) return;
    if (event.key === "Delete") {
      void close(current.id);
    } else if (event.key === "F2" && current.renamable) {
      renaming = current.id;
    }
  }

  /** Closes a tab. The focus that goes with it moves to the tab in front, or to "New SQL tab". */
  async function close(id: string): Promise<void> {
    const hadFocus = strip.contains(document.activeElement);
    await app.queries.closeTab(id);
    await tick();
    if (!hadFocus || document.activeElement !== document.body) return;
    const next =
      strip.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]') ??
      strip.querySelector<HTMLElement>(":scope > button");
    next?.focus();
  }

  async function commit(id: string, text: string): Promise<void> {
    const tab = app.tabs.find(id);
    const title = text.trim();
    renaming = null;
    if (tab?.renamable && title !== "" && title !== label(tab)) await tab.rename(title);
  }
</script>

<div class="strip" bind:this={strip}>
  <div
    class="tabs"
    role="tablist"
    aria-label="Open tabs"
    {@attach roving({
      orientation: "horizontal",
      wrap: true,
      onMove: (index) => {
        const target = app.tabs.tabs[index];
        if (target) app.tabs.activeId = target.id;
      },
    })}
  >
    {#each app.tabs.tabs as tab, index (tab.id)}
      {const active = $derived(tab.id === app.tabs.activeId)}
      {const connection = $derived(connectionOf(tab))}
      {const target = $derived(connection ? presentTarget(connection) : null)}
      <div class={["tab", active && "active"]} data-tone={target?.tone}>
        {#if renaming === tab.id}
          <InlineRename
            class="m-input small rename"
            label="Tab name"
            value={label(tab)}
            onCommit={(text) => void commit(tab.id, text)}
            onCancel={() => (renaming = null)}
          />
        {:else}
          <button
            id="tab-{tab.id}"
            type="button"
            role="tab"
            class="label"
            aria-selected={active}
            aria-keyshortcuts={tab.renamable ? "Delete F2" : "Delete"}
            tabindex={active ? 0 : -1}
            title={[label(tab), tab.typeLabel, connection?.name, target?.text]
              .filter(Boolean)
              .join(" · ")}
            onclick={() => (app.tabs.activeId = tab.id)}
            ondblclick={() => tab.renamable && (renaming = tab.id)}
            onkeydown={(e) => onKey(e, index)}
          >
            {#if connection}
              <span class="target"><TargetIcon environment={connection.environment} /></span>
            {/if}
            <span class="text">{label(tab)}</span>
            {#if tab.busy}
              <span class="running" aria-label="Running"> ● </span>
            {:else if tab.kind === "query" && tab.unseen}
              <span class="unseen">new</span>
            {/if}
            <span class="env">{connection?.name ?? ""}</span>
          </button>
          <button
            type="button"
            class="close"
            title="Close tab. With the keyboard, press Delete on the tab."
            aria-hidden="true"
            tabindex="-1"
            onclick={() => void close(tab.id)}
          >
            <X size={14} aria-hidden="true" />
          </button>
        {/if}
      </div>
    {/each}
  </div>
  <IconButton
    icon={Plus}
    label={commands.get("newTab").label}
    onclick={() => void commands.get("newTab").run()}
  />
</div>

<style>
  .strip {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: none;
    min-height: 36px;
    padding: 0 8px 0 12px;
    border-bottom: 1px solid var(--mirno-rule);
    background: var(--mirno-rail);
  }
  .tabs {
    display: flex;
    min-width: 0;
    overflow-x: auto;
    overflow-y: hidden;
    /* The tab in front is always scrolled into view. A bar here would make the strip taller. */
    scrollbar-width: none;
    flex: 1;
    align-self: stretch;
    align-items: stretch;
  }
  /* A tab keeps its own width and the strip scrolls, so a target is never cut to "Pro…". */
  .tab {
    display: flex;
    align-items: center;
    flex: none;
    max-width: 320px;
    border-bottom: 2px solid transparent;
    --tone: var(--mirno-accent);
  }
  .tab[data-tone="info"] {
    --tone: var(--mirno-info);
  }
  .tab[data-tone="review"] {
    --tone: var(--mirno-review);
  }
  .tab[data-tone="production"] {
    --tone: var(--mirno-production);
  }
  .tab.active {
    border-bottom-color: var(--tone);
    background: var(--mirno-surface);
  }
  .target {
    display: inline-flex;
    flex: none;
    color: var(--tone);
  }
  .unseen {
    flex: none;
    padding: 0 5px;
    border: 1px solid var(--mirno-info);
    border-radius: 3px;
    color: var(--mirno-info);
    font-size: 11px;
    font-weight: 600;
    line-height: 14px;
  }
  .label {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 34px;
    line-height: 20px;
    padding: 0 4px 0 10px;
    border: 0;
    background: none;
    color: var(--mirno-muted);
    min-width: 0;
  }
  .tab.active .label {
    color: var(--mirno-ink);
    font-weight: 600;
  }
  .text {
    flex: 0 1 auto;
    min-width: 6ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .env {
    flex: none;
    max-width: 18ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-weight: 400;
  }
  .running {
    color: var(--mirno-info);
    font-size: 10px;
  }
  .close {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--mirno-hit);
    height: var(--mirno-hit);
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
  }
  .close:hover {
    background: var(--mirno-active);
    color: var(--mirno-ink);
  }
  .tab :global(.rename) {
    margin: 3px 4px;
    border-color: var(--mirno-accent);
  }
</style>
