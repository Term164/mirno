<script lang="ts">
  import { Ellipsis, Pin, PinOff, Pencil, Search, Trash } from "@lucide/svelte";
  import { defaults, type ThreadSummary } from "@mirno/contracts";
  import { DropdownMenu } from "bits-ui";
  import { useApp, useUi } from "../context";
  import { groupByDate } from "../lib/dates";

  const app = useApp();
  const ui = useUi();

  let renaming = $state<string | null>(null);
  let draftTitle = $state("");
  let deleting = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const pinned = $derived(
    app.threads.list
      .filter((t) => t.pinned)
      .sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt)),
  );
  const groups = $derived(
    groupByDate(
      app.threads.list.filter((t) => !t.pinned),
      app.now,
    ),
  );

  function onSearch(): void {
    clearTimeout(timer);
    timer = setTimeout(() => void app.threads.refresh(), defaults.threads.searchDelayMs);
  }

  function open(thread: ThreadSummary): void {
    void app.threads.open(thread.id);
  }

  function startRename(thread: ThreadSummary): void {
    renaming = thread.id;
    draftTitle = thread.title;
    queueMicrotask(() => document.getElementById(`rename-${thread.id}`)?.focus());
  }

  async function commitRename(thread: ThreadSummary): Promise<void> {
    const title = draftTitle;
    renaming = null;
    await app.threads.rename(thread.id, title);
  }
</script>

<div class="threads">
  <label class="search">
    <Search size={14} aria-hidden="true" />
    <input
      type="search"
      placeholder="Search threads"
      aria-label="Search threads"
      bind:value={app.threads.search}
      oninput={onSearch}
    />
  </label>

  {#snippet row(thread: ThreadSummary)}
    <li class={["item", thread.id === app.threads.activeId && "selected"]}>
      {#if renaming === thread.id}
        <input
          id="rename-{thread.id}"
          class="rename"
          aria-label="Thread title"
          bind:value={draftTitle}
          onkeydown={(e) => {
            if (e.key === "Enter") void commitRename(thread);
            else if (e.key === "Escape") {
              e.stopPropagation();
              renaming = null;
            }
          }}
          onblur={() => void commitRename(thread)}
        />
      {:else if deleting === thread.id}
        <div class="confirm" role="group" aria-label="Delete {thread.title}?">
          <span>Delete this thread?</span>
          <button
            type="button"
            class="danger"
            onclick={() => ((deleting = null), void app.threads.delete(thread.id))}
          >
            Delete
          </button>
          <button type="button" onclick={() => (deleting = null)}>Keep</button>
        </div>
      {:else}
        <button
          type="button"
          class="title"
          aria-current={thread.id === app.threads.activeId ? "true" : undefined}
          title={thread.title}
          onclick={() => open(thread)}
        >
          {#if thread.pinned}<Pin size={12} aria-hidden="true" /><span class="mirno-sr-only">
              Pinned.
            </span>{/if}
          <span class="text">{thread.title}</span>
        </button>
        <DropdownMenu.Root>
          <DropdownMenu.Trigger class="more" aria-label="Actions for {thread.title}">
            <Ellipsis size={16} aria-hidden="true" />
          </DropdownMenu.Trigger>
          <DropdownMenu.Portal>
            <DropdownMenu.Content class="mirno-menu" align="end" sideOffset={2}>
              <DropdownMenu.Item class="mirno-menu-item" onSelect={() => startRename(thread)}>
                <Pencil size={14} aria-hidden="true" /> Rename
              </DropdownMenu.Item>
              <DropdownMenu.Item
                class="mirno-menu-item"
                onSelect={() => void app.threads.pin(thread.id, !thread.pinned)}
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

  {#if app.threads.list.length === 0}
    <p class="empty">
      {app.threads.search.trim()
        ? "No threads match this search."
        : "No threads yet. Ask a question in the agent pane, or just write SQL."}
    </p>
  {/if}

  {#if pinned.length > 0}
    <h3 class="group">Pinned</h3>
    <ul>
      {#each pinned as thread (thread.id)}{@render row(thread)}{/each}
    </ul>
  {/if}
  {#each groups as group (group.group)}
    <h3 class="group">{group.group}</h3>
    <ul>
      {#each group.items as thread (thread.id)}{@render row(thread)}{/each}
    </ul>
  {/each}
</div>

<style>
  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 28px;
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
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .item {
    display: flex;
    align-items: center;
    min-height: 28px;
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
    min-height: 28px;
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
  :global(.more) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    flex: none;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
    opacity: 0;
  }
  .item:hover :global(.more),
  .item:focus-within :global(.more),
  :global(.more[data-state="open"]) {
    opacity: 1;
  }
  :global(.more:hover) {
    color: var(--mirno-ink);
  }
  .rename {
    flex: 1;
    min-height: 28px;
    padding: 0 8px;
    border: 1px solid var(--mirno-accent);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
  .confirm {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 2px 8px;
  }
  .confirm button {
    min-height: 24px;
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
  .confirm .danger {
    border-color: var(--mirno-production);
    color: var(--mirno-production);
    font-weight: 600;
  }
  .empty {
    padding: 16px 8px;
    color: var(--mirno-muted);
  }
</style>
