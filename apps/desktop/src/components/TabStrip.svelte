<script lang="ts">
  import { Plus, X } from "@lucide/svelte";
  import { useApp } from "../context";
  import type { Tab } from "../lib/state/tabs.svelte";
  import IconButton from "./IconButton.svelte";

  const app = useApp();
  let renaming = $state<string | null>(null);
  let draft = $state("");

  function label(tab: Tab): string {
    if (tab.kind === "query") return tab.title;
    if (tab.kind === "schema") return `Schema · ${app.connection(tab.connectionId)?.name ?? ""}`;
    return app.proposals.list.find((p) => p.id === tab.proposalId)?.title ?? "Proposal";
  }

  function kindLabel(tab: Tab): string {
    return tab.kind === "query" ? "SQL" : tab.kind === "schema" ? "Schema" : "Change proposal";
  }

  function targetName(tab: Tab): string {
    const id =
      tab.kind === "proposal"
        ? app.proposals.list.find((p) => p.id === tab.proposalId)?.target.connectionId
        : tab.connectionId;
    return app.connection(id ?? null)?.name ?? "";
  }

  // The tab in use stays in view when there are more tabs than fit.
  $effect(() => {
    const id = app.tabs.activeId;
    if (id)
      document.getElementById(`tab-${id}`)?.scrollIntoView({ block: "nearest", inline: "nearest" });
  });

  function onKey(event: KeyboardEvent, index: number): void {
    const tabs = app.tabs.tabs;
    let target: Tab | undefined;
    if (event.key === "ArrowRight") target = tabs[(index + 1) % tabs.length];
    else if (event.key === "ArrowLeft") target = tabs[(index - 1 + tabs.length) % tabs.length];
    else if (event.key === "Home") target = tabs[0];
    else if (event.key === "End") target = tabs.at(-1);
    else if (event.key === "Delete") {
      const current = tabs[index];
      if (current) void app.queries.closeTab(current.id);
      return;
    } else if (event.key === "F2") {
      const current = tabs[index];
      if (current?.kind === "query") startRename(current.id, current.title);
      return;
    } else return;
    event.preventDefault();
    if (target) {
      app.tabs.activeId = target.id;
      queueMicrotask(() => document.getElementById(`tab-${target.id}`)?.focus());
    }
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
    if (tab?.kind === "query" && title !== "" && title !== tab.title) await tab.rename(title);
  }
</script>

<div class="strip">
  <div class="tabs" role="tablist" aria-label="Open tabs">
    {#each app.tabs.tabs as tab, index (tab.id)}
      {const active = $derived(tab.id === app.tabs.activeId)}
      <div
        class={["tab", active && "active"]}
        data-env={tab.kind !== "proposal"
          ? app.connection(tab.kind === "query" || tab.kind === "schema" ? tab.connectionId : null)
              ?.environment
          : undefined}
      >
        {#if renaming === tab.id}
          <input
            id="rename-tab-{tab.id}"
            class="rename"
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
            title="{label(tab)} · {kindLabel(tab)} · {targetName(tab)}"
            onclick={() => (app.tabs.activeId = tab.id)}
            ondblclick={() => tab.kind === "query" && startRename(tab.id, tab.title)}
            onkeydown={(e) => onKey(e, index)}
          >
            <span class="text">{label(tab)}</span>
            {#if tab.kind === "query" && tab.running}<span class="running" aria-label="Running">
                ●
              </span>{/if}
            <span class="env">{targetName(tab)}</span>
          </button>
          <button
            type="button"
            class="close"
            aria-label="Close {label(tab)}"
            title="Close tab"
            tabindex="-1"
            onclick={() => void app.queries.closeTab(tab.id)}
          >
            <X size={14} aria-hidden="true" />
          </button>
        {/if}
      </div>
    {/each}
  </div>
  <IconButton icon={Plus} label="New SQL tab" onclick={() => void app.queries.newQueryTab()} />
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
    min-height: 24px;
    margin: 3px 4px;
    padding: 0 6px;
    border: 1px solid var(--mirno-accent);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
</style>
