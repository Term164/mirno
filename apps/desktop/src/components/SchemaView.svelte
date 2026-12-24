<script lang="ts">
  import { RefreshCw } from "@lucide/svelte";
  import { StateNotice, inert } from "@mirno/views";
  import { useApp } from "../context";
  import { relativeTime } from "../lib/dates";
  import { entryGroups } from "../lib/explorer/entries";
  import type { SchemaTab } from "../lib/state/tabs.svelte";
  import CatalogError from "./CatalogError.svelte";
  import ObjectDetails from "./ObjectDetails.svelte";
  import TableDefinition from "./TableDefinition.svelte";

  interface Props {
    tab: SchemaTab;
  }

  let { tab }: Props = $props();
  const app = useApp();

  const connection = $derived(app.connection(tab.connectionId));
  const cat = $derived(app.connections.catalogs.get(tab.connectionId));
  const catalog = $derived(cat?.catalog ?? null);
  const groups = $derived(entryGroups(catalog));
  const selected = $derived.by(() => {
    const entries = groups.flatMap((group) => group.entries);
    return entries.find((entry) => entry.id === tab.selected) ?? entries[0] ?? null;
  });

  $effect(() => {
    tab.shownTable = selected?.kind === "table" ? selected.id : null;
  });

  let list = $state<HTMLElement>();
  $effect(() => {
    // An entry picked in the Explorer can be far down the list.
    if (selected) list?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  });

  $effect(() => {
    if (!app.connections.catalogs.has(tab.connectionId))
      void app.connections.loadCatalog(tab.connectionId);
  });
</script>

<div class="schema">
  <aside class="list" aria-label="What the database holds" bind:this={list}>
    {#each groups as group (group.label)}
      <h2>{group.label}</h2>
      <ul>
        {#each group.entries as entry (entry.id)}
          <li>
            <button
              type="button"
              aria-current={selected === entry ? "true" : undefined}
              class={selected === entry ? "active" : undefined}
              title={inert(entry.name)}
              onclick={() => (tab.selected = entry.id)}
            >
              {inert(entry.name)}
            </button>
          </li>
        {/each}
      </ul>
    {/each}
    {#if catalog?.objects.incomplete}<p class="note">{catalog.objects.incomplete}</p>{/if}
  </aside>

  <section class="detail" aria-label="Definition">
    {#if cat?.status === "loading" && !catalog}
      <p role="status">Reading the schema.</p>
    {:else if cat?.status === "error"}
      <CatalogError
        message={cat.error?.message}
        onRetry={() => void app.connections.loadCatalog(tab.connectionId, true)}
      />
    {:else if !catalog || !selected || !connection}
      <StateNotice
        tone="neutral"
        title="Nothing to show"
        body="This account sees no tables, views or functions here."
      />
    {:else}
      <div class="page">
        {#key selected.id}
          {#if selected.kind === "table"}
            <TableDefinition
              table={selected.table}
              {catalog}
              {connection}
              ask={tab.askAbout(selected.id)}
              onSelect={(id) => (tab.selected = id)}
            />
          {:else}
            <ObjectDetails object={selected} {connection} />
          {/if}
        {/key}
        <p class="note">
          Indexed {relativeTime(catalog.indexedAt, app.clock.now)}
          <button
            type="button"
            class="m-btn small"
            onclick={() => void app.connections.loadCatalog(tab.connectionId, true)}
          >
            <RefreshCw size={12} aria-hidden="true" /> Refresh
          </button>
        </p>
      </div>
    {/if}
  </section>
</div>

<style>
  .schema {
    display: flex;
    height: 100%;
    min-height: 0;
  }
  .list {
    width: 220px;
    flex: none;
    overflow: auto;
    padding: 8px;
    border-right: 1px solid var(--mirno-rule);
  }
  .list h2 {
    margin: 0;
    padding: 12px 8px 4px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .list h2:first-child {
    padding-top: 4px;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .list button {
    display: block;
    width: 100%;
    min-height: var(--mirno-row-height);
    padding: 0 8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    overflow: hidden;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .list button:hover {
    background: var(--mirno-hover);
  }
  .list button.active {
    background: var(--mirno-selected);
    font-weight: 600;
  }
  .detail {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 24px;
  }
  .page {
    max-width: 760px;
  }
  .note {
    margin: 24px 0 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .list .note {
    margin-top: 12px;
    padding: 0 8px;
    line-height: var(--mirno-leading-meta);
  }
  .note .m-btn {
    margin-left: 8px;
  }
</style>
