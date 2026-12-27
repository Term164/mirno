<script lang="ts">
  import type { CatalogTable, Cell, ResultColumn } from "@mirno/contracts";
  import { inert } from "@mirno/views";
  import { labelOf, previewOf } from "../../lib/follow/label";

  interface Props {
    table: CatalogTable;
    columns: readonly ResultColumn[];
    cells: readonly Cell[];
    /** Columns that the place of the row already speaks for. */
    said: readonly string[];
    /** Goes on to the row. Null where nothing tells the rows of the table apart. */
    onGo: (() => void) | null;
  }

  let { table, columns, cells, said, onGo }: Props = $props();

  const label = $derived(labelOf(table, columns, cells));
  const more = $derived(previewOf(table, columns, cells, said));
</script>

{#snippet content()}
  {#if label.key !== ""}<span class="key">{label.key}</span>{/if}
  {#if label.name !== null}<span class="name">{label.name}</span>{/if}
  {#if more.length > 0}<span class="more">{more.join(" · ")}</span>{/if}
{/snippet}

{#if onGo}
  <button type="button" class="found" title="Follow {inert(table.name)} {label.key}" onclick={onGo}>
    {@render content()}
  </button>
{:else}
  <div class="found">{@render content()}</div>
{/if}

<style>
  .found {
    display: flex;
    align-items: baseline;
    gap: var(--mirno-space-2);
    box-sizing: border-box;
    width: 100%;
    min-height: var(--mirno-hit);
    padding: 6px var(--mirno-space-3);
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    white-space: nowrap;
  }
  button.found {
    cursor: pointer;
    transition: background var(--mirno-duration-hover);
  }
  button.found:hover {
    background: var(--mirno-selected);
  }
  button.found:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: -2px;
  }
  .key {
    flex: 0 1 auto;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  .name {
    flex: 0 1 auto;
    font-weight: 600;
  }
  .more {
    flex: 1 1 0;
    color: var(--mirno-muted);
  }
  .found > * {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
