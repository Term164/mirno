<script lang="ts">
  import { Check, ChevronDown, Plus, X } from "@lucide/svelte";
  import { DropdownMenu } from "bits-ui";
  import { tick } from "svelte";
  import { useApp, useUi } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { TargetIcon, presentTarget, roving } from "@mirno/views";
  import { countOutOfView, tabListLabel, type Span } from "../lib/rules/tab-list";
  import type { Tab } from "../lib/state/tabs.svelte";
  import IconButton from "./IconButton.svelte";
  import InlineRename from "./InlineRename.svelte";

  const app = useApp();
  const ui = useUi();
  const commands = useCommands();
  const reopenTab = $derived(commands.get("reopenTab"));
  let renaming = $state<string | null>(null);
  let strip: HTMLElement | undefined;
  let list: HTMLElement;
  /** Tabs with a new result whose mark is scrolled out of the strip. */
  let newOutOfView = $state(0);

  const isNew = (tab: Tab): boolean => tab.kind === "query" && tab.unseen && !tab.busy;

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
    if (strip) watcher.observe(strip);
    return () => watcher.disconnect();
  });

  // The button for the list says when something new is where the person cannot see it. It is
  // counted again when a result arrives, when the strip is scrolled and when its width changes.
  $effect(() => {
    const ids = app.tabs.tabs.filter(isNew).map((tab) => tab.id);
    const span = (element: Element): Span => {
      const box = element.getBoundingClientRect();
      return { start: box.left, end: box.right };
    };
    const count = (): void => {
      const marks = ids.flatMap((id) => {
        const mark = document.getElementById(`tab-${id}`)?.querySelector(".unseen");
        return mark ? [span(mark)] : [];
      });
      newOutOfView = countOutOfView(marks, span(list));
    };
    // Counted in the next frame: the mark on the button changes the width that is being watched.
    let frame = 0;
    const soon = (): void => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(count);
    };
    void tick().then(soon);
    const watcher = new ResizeObserver(soon);
    watcher.observe(list);
    list.addEventListener("scroll", soon, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      watcher.disconnect();
      list.removeEventListener("scroll", soon);
    };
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

  /**
   * Closes a tab. The focus that goes with it moves to the tab in front. After the last tab the
   * strip is gone and the conversation has the window, so it moves to the question field.
   */
  async function close(id: string): Promise<void> {
    const hadFocus = strip?.contains(document.activeElement);
    await app.queries.closeTab(id);
    await tick();
    if (!hadFocus || document.activeElement !== document.body) return;
    const next = strip?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
    if (next) next.focus();
    else ui.composerFocus.request();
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
    bind:this={list}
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
            {:else if isNew(tab)}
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
  {#if app.tabs.tabs.length > 0}
    <DropdownMenu.Root bind:open={ui.tabListOpen}>
      <DropdownMenu.Trigger
        class="all-tabs"
        aria-label={tabListLabel(app.tabs.tabs.length, newOutOfView)}
        title={tabListLabel(app.tabs.tabs.length, newOutOfView)}
      >
        {#if newOutOfView > 0}<span class="unseen">new</span>{/if}
        <ChevronDown size={16} aria-hidden="true" />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content class="mirno-menu tab-list" align="end" sideOffset={4}>
          <DropdownMenu.Group>
            <DropdownMenu.GroupHeading class="mirno-menu-heading">
              Open tabs
            </DropdownMenu.GroupHeading>
            {#each app.tabs.tabs as tab (tab.id)}
              {const connection = $derived(connectionOf(tab))}
              {const target = $derived(connection ? presentTarget(connection) : null)}
              <DropdownMenu.Item
                class="mirno-menu-item"
                onSelect={() => (app.tabs.activeId = tab.id)}
              >
                <span class="check">
                  {#if tab.id === app.tabs.activeId}
                    <Check size={14} aria-hidden="true" />
                    <span class="mirno-sr-only">In front.</span>
                  {/if}
                </span>
                <span class="item-text">{label(tab)}</span>
                {#if tab.busy}
                  <span class="item-meta">Running</span>
                {:else if isNew(tab)}
                  <span class="unseen">new</span>
                {/if}
                {#if connection && target}
                  <span class="item-target" data-tone={target.tone}>
                    <TargetIcon environment={connection.environment} />
                    {connection.name}
                  </span>
                {/if}
              </DropdownMenu.Item>
            {/each}
          </DropdownMenu.Group>
          {#if !reopenTab.disabled}
            <DropdownMenu.Separator class="mirno-menu-sep" />
            <DropdownMenu.Item class="mirno-menu-item" onSelect={() => void reopenTab.run()}>
              <span class="check"></span>
              <span class="item-text">{reopenTab.label}</span>
              <span class="item-meta">{reopenTab.shortcutLabel}</span>
            </DropdownMenu.Item>
          {/if}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  {/if}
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
  .strip :global(.all-tabs) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    flex: none;
    min-width: var(--mirno-hit);
    height: var(--mirno-hit);
    padding: 0 4px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
  }
  .strip :global(.all-tabs:hover),
  .strip :global(.all-tabs[data-state="open"]) {
    background: var(--mirno-active);
    color: var(--mirno-ink);
  }
  :global(.tab-list) {
    max-height: min(60vh, 480px);
    overflow-y: auto;
  }
  :global(.tab-list) .check {
    display: inline-flex;
    flex: none;
    width: 14px;
  }
  :global(.tab-list) .item-text {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.tab-list) .item-meta {
    flex: none;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  :global(.tab-list) .item-target {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex: none;
    margin-left: 8px;
    color: var(--mirno-accent);
    font-size: var(--mirno-text-meta);
  }
  :global(.tab-list) .item-target[data-tone="info"] {
    color: var(--mirno-info);
  }
  :global(.tab-list) .item-target[data-tone="review"] {
    color: var(--mirno-review);
  }
  :global(.tab-list) .item-target[data-tone="production"] {
    color: var(--mirno-production);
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
