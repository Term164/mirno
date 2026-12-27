<script lang="ts">
  import { Ellipsis, Pin, PinOff, Pencil, Search, Trash } from "@lucide/svelte";
  import { defaults, type ThreadSummary } from "@mirno/contracts";
  import { DropdownMenu } from "bits-ui";
  import { useApp, useUi } from "../context";
  import { groupByDate } from "../lib/dates";
  import InlineRename from "./InlineRename.svelte";

  const app = useApp();
  const ui = useUi();

  let renaming = $state<string | null>(null);
  let deleting = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const pinned = $derived(
    app.threads.list.items
      .filter((t) => t.pinned)
      .sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt)),
  );
  const groups = $derived(
    groupByDate(
      app.threads.list.items.filter((t) => !t.pinned),
      app.clock.now,
    ),
  );

  function onSearch(): void {
    clearTimeout(timer);
    timer = setTimeout(() => void app.threads.list.refresh(), defaults.threads.searchDelayMs);
  }

  function open(thread: ThreadSummary): void {
    ui.layout.show("agent");
    void app.threads.conversations.open(thread.id);
  }

  /** What the person has to know of a thread without opening it. */
  function mark({ id }: ThreadSummary): { text: string; kind: "asks" | "new" } | null {
    if (app.access.waitsIn(id)) return { text: "asks you", kind: "asks" };
    return app.threads.conversations.conversations.get(id)?.unseen
      ? { text: "new", kind: "new" }
      : null;
  }

  async function commitRename(thread: ThreadSummary, title: string): Promise<void> {
    renaming = null;
    if (title.trim() !== thread.title) await app.threads.list.rename(thread.id, title);
  }
</script>

<div class="threads">
  <label class="search">
    <Search size={14} aria-hidden="true" />
    <input
      type="search"
      placeholder="Search threads"
      aria-label="Search threads"
      bind:value={app.threads.list.search}
      oninput={onSearch}
    />
  </label>

  {#snippet row(thread: ThreadSummary)}
    {const marked = $derived(mark(thread))}
    <li class={["item", thread.id === app.threads.list.activeId && "selected"]}>
      {#if renaming === thread.id}
        <InlineRename
          class="m-input rename"
          label="Thread title"
          value={thread.title}
          onCommit={(text) => void commitRename(thread, text)}
          onCancel={() => (renaming = null)}
        />
      {:else if deleting === thread.id}
        <div class="confirm" role="group" aria-label="Delete {thread.title}?">
          <span>Delete this thread?</span>
          <button
            type="button"
            class="m-btn small danger"
            onclick={() => ((deleting = null), void app.threads.list.delete(thread.id))}
          >
            Delete
          </button>
          <button type="button" class="m-btn small" onclick={() => (deleting = null)}>Keep</button>
        </div>
      {:else}
        <button
          type="button"
          class="title"
          aria-current={thread.id === app.threads.list.activeId ? "true" : undefined}
          title={thread.title}
          onclick={() => open(thread)}
        >
          {#if thread.pinned}<Pin size={12} aria-hidden="true" /><span class="mirno-sr-only">
              Pinned.
            </span>{/if}
          <span class="text">{thread.title}</span>
          {#if marked}<span class="mark {marked.kind}">{marked.text}</span>{/if}
        </button>
        <DropdownMenu.Root>
          <DropdownMenu.Trigger class="thread-actions" aria-label="Actions for {thread.title}">
            <Ellipsis size={16} aria-hidden="true" />
          </DropdownMenu.Trigger>
          <DropdownMenu.Portal>
            <DropdownMenu.Content class="mirno-menu" align="end" sideOffset={2}>
              <DropdownMenu.Item class="mirno-menu-item" onSelect={() => (renaming = thread.id)}>
                <Pencil size={14} aria-hidden="true" /> Rename
              </DropdownMenu.Item>
              <DropdownMenu.Item
                class="mirno-menu-item"
                onSelect={() => void app.threads.list.pin(thread.id, !thread.pinned)}
              >
                {#if thread.pinned}<PinOff size={14} aria-hidden="true" /> Unpin{:else}<Pin
                    size={14}
                    aria-hidden="true"
                  /> Pin{/if}
              </DropdownMenu.Item>
              <DropdownMenu.Item class="mirno-menu-item" onSelect={() => (deleting = thread.id)}>
                <Trash size={14} aria-hidden="true" /> Delete
              </DropdownMenu.Item>
            </DropdownMenu.Content>
          </DropdownMenu.Portal>
        </DropdownMenu.Root>
      {/if}
    </li>
  {/snippet}

  {#if app.threads.list.items.length === 0}
    <p class="mirno-empty">
      {app.threads.list.search.trim()
        ? "No threads match this search."
        : "No threads yet. Ask a question, or just write SQL."}
    </p>
  {/if}

  {#if pinned.length > 0}
    <h2 class="group">Pinned</h2>
    <ul class="mirno-list">
      {#each pinned as thread (thread.id)}{@render row(thread)}{/each}
    </ul>
  {/if}
  {#each groups as group (group.group)}
    <h2 class="group">{group.group}</h2>
    <ul class="mirno-list">
      {#each group.items as thread (thread.id)}{@render row(thread)}{/each}
    </ul>
  {/each}
</div>

<style>
  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: var(--mirno-row-height);
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-muted);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: none;
    outline: none;
    color: var(--mirno-ink);
  }
  .search:focus-within {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
  .group {
    margin: 16px 0 4px;
    padding: 0 8px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    font-weight: 500;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .item {
    display: flex;
    align-items: center;
    min-height: var(--mirno-row-height);
    border-radius: var(--mirno-radius-control);
    position: relative;
  }
  .item:hover {
    background: var(--mirno-hover);
  }
  .item.selected {
    background: var(--mirno-selected);
  }
  .item.selected .title {
    color: var(--mirno-accent);
    font-weight: 600;
  }
  .title {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: var(--mirno-row-height);
    padding: 0 8px;
    border: 0;
    background: none;
    text-align: left;
    color: var(--mirno-ink);
  }
  .text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mark {
    flex: none;
    margin-left: auto;
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .mark.asks {
    color: var(--mirno-review);
  }
  .mark.new {
    color: var(--mirno-info);
  }
  /* Takes no room until it is wanted, so a title is cut only where the pane ends. */
  .item :global(.thread-actions) {
    position: absolute;
    top: 0;
    right: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--mirno-row-height);
    height: var(--mirno-row-height);
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
    opacity: 0;
  }
  .item:hover :global(.thread-actions),
  .item:focus-within :global(.thread-actions),
  .item :global(.thread-actions[data-state="open"]) {
    opacity: 1;
  }
  .item:hover .title,
  .item:focus-within .title,
  .item:has(:global(.thread-actions[data-state="open"])) .title {
    padding-right: var(--mirno-row-height);
  }
  .item :global(.thread-actions:hover) {
    color: var(--mirno-ink);
  }
  .item :global(.rename) {
    flex: 1;
    min-width: 0;
    border-color: var(--mirno-accent);
  }
  .confirm {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 2px 8px;
  }
</style>
