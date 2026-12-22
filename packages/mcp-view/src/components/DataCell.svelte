<script lang="ts">
  import type { Cell } from "@mirno/contracts";
  import { describeCell } from "../format";
  import type { ViewColumn } from "../model";

  let { cell, column }: { cell: Cell; column: ViewColumn } = $props();

  const view = $derived(describeCell(cell, column));
</script>

<td class={view.numeric ? "numeric" : undefined}>
  {#if view.kind === "null"}
    <span class="null" aria-label="NULL">NULL</span>
  {:else if view.kind === "empty"}
    <span class="empty" aria-label="empty text">empty</span>
  {:else}
    <span title={view.text}>{view.text}</span>
    {#if view.truncated}
      <span class="cut" aria-label={view.label}>&hellip;</span>
    {/if}
  {/if}
</td>

<style>
  td {
    padding: 3px var(--mirno-space-3);
    text-align: left;
    white-space: nowrap;
    border-bottom: 1px solid var(--mirno-rule);
    max-width: 28ch;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  td.numeric {
    text-align: right;
  }
  .null {
    color: var(--mirno-muted);
    font-style: italic;
    font-size: var(--mirno-text-meta);
    letter-spacing: 0.04em;
  }
  .empty {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    border: 1px solid var(--mirno-rule);
    border-radius: 4px;
    padding: 0 4px;
  }
  .cut {
    color: var(--mirno-muted);
  }
</style>
