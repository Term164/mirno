<script lang="ts">
  import { Plus, X } from "@lucide/svelte";
  import { tick } from "svelte";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { nextIndex } from "@mirno/views";
  import type { Tab } from "../lib/state/tabs.svelte";
  import IconButton from "./IconButton.svelte";

  const app = useApp();
  const commands = useCommands();
  let renaming = $state<string | null>(null);
  let draft = $state("");
  let strip: HTMLElement;

  const label = (tab: Tab): string => tab.label(app.tabLookup);
  const connectionOf = (tab: Tab) => app.connection(tab.connectionOf(app.tabLookup));

  // The tab in use stays in view when there are more tabs than fit.
  $effect(() => {
    const id = app.tabs.activeId;
    if (id)
      document.getElementById(`tab-${id}`)?.scrollIntoView({ block: "nearest", inline: "nearest" });
  });

  function onKey(event: KeyboardEvent, index: number): void {
    const tabs = app.tabs.tabs;
    const moved = nextIndex(index, event.key, {
      count: tabs.length,
      axis: "horizontal",
      wrap: true,
    });
    if (moved !== null) {
      event.preventDefault();
      const target = tabs[moved];
      if (!target) return;
      app.tabs.activeId = target.id;
      queueMicrotask(() => document.getElementById(`tab-${target.id}`)?.focus());
      return;
    }
    const current = tabs[index];
    if (!current) return;
    if (event.key === "Delete") {
      void close(current.id);
    } else if (event.key === "F2" && current.renamable) {
      startRename(current.id, label(current));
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

  function startRename(id: string, title: string): void {
    renaming = id;
    draft = title;
    queueMicrotask(() => document.getElementById(`rename-tab-${id}`)?.focus());
  }

  async function commit(id: string): Promise<void> {
    const tab = app.tabs.find(id);
    const title = draft.trim();
    renaming = null;
    if (tab?.renamable && title !== "" && title !== label(tab)) await tab.rename(title);
  }
</script>

<div class="strip" bind:this={strip}>
  <div class="tabs" role="tablist" aria-label="Open tabs">
    {#each app.tabs.tabs as tab, index (tab.id)}
      {const active = $derived(tab.id === app.tabs.activeId)}
      <div class={["tab", active && "active"]} data-env={connectionOf(tab)?.environment}>
        {#if renaming === tab.id}
          <input
            id="rename-tab-{tab.id}"
            class="m-input small rename"
            aria-label="Tab name"
            bind:value={draft}
            onkeydown={(e) => {
              if (e.key === "Enter") void commit(tab.id);
              else if (e.key === "Escape") {
                e.stopPropagation();
                renaming = null;
              }
            }}
            onblur={() => void commit(tab.id)}
          />
        {:else}
          <button
            id="tab-{tab.id}"
            type="button"
            role="tab"
            class="label"
            aria-selected={active}
            tabindex={active ? 0 : -1}
            title="{label(tab)} · {tab.typeLabel} · {connectionOf(tab)?.name ?? ''}"
            onclick={() => (app.tabs.activeId = tab.id)}
            ondblclick={() => tab.renamable && startRename(tab.id, label(tab))}
            onkeydown={(e) => onKey(e, index)}
          >
            <span class="text">{label(tab)}</span>
            {#if tab.busy}<span class="running" aria-label="Running"> ● </span>{/if}
            <span class="env">{connectionOf(tab)?.name ?? ""}</span>
          </button>
          <button
            type="button"
            class="close"
            aria-label="Close {label(tab)}"
            title="Close tab"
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
    flex: 1;
    align-self: stretch;
    align-items: stretch;
  }
  .tab {
    display: flex;
    align-items: center;
    flex: 0 1 auto;
    max-width: 320px;
    min-width: 170px;
    border-bottom: 2px solid transparent;
  }
  .tab.active {
    border-bottom-color: var(--mirno-accent);
    background: var(--mirno-surface);
  }
  .tab[data-env="production"].active {
    border-bottom-color: var(--mirno-production);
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
    width: 24px;
    height: 24px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
  }
  .close:hover {
    background: var(--mirno-active);
    color: var(--mirno-ink);
  }
  .rename {
    margin: 3px 4px;
    border-color: var(--mirno-accent);
  }
</style>
