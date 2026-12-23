<script lang="ts">
  import type { Cell } from "@mirno/contracts";
  import { inert } from "@mirno/views/plain";
  import type { ViewResult } from "../load";
  import DataCell from "./DataCell.svelte";

  const NULL_CELL: Cell = { t: "null" };

  let { result, limit }: { result: ViewResult; limit: number } = $props();

  const shown = $derived(result.rows.slice(0, limit));
  const hidden = $derived(Math.max(0, result.rowCount - shown.length));
</script>

<div class="frame">
  <!-- The scroll region is focusable so keyboard users can scroll it. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="scroll" role="region" aria-label="Result table" tabindex="0">
    <table>
      <caption class="mirno-sr-only">
        {inert(result.title)}. {result.rowCount.toLocaleString("en-US")}
        {result.rowCount === 1 ? "row" : "rows"}.
      </caption>
      <thead>
        <tr>
          {#each result.columns as column (column.id)}
            <th scope="col" data-type={column.type}>{inert(column.name)}</th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each shown as row, r (r)}
          <tr>
            {#each result.columns as column, c (column.id)}
              <DataCell cell={row[c] ?? NULL_CELL} {column} />
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
  {#if result.rowCount === 0}
    <p class="note">No rows matched.</p>
  {:else if hidden > 0}
    <p class="note">
      Showing {shown.length.toLocaleString("en-US")} of {result.rowCount.toLocaleString("en-US")} rows.
      {#if result.truncated}The query stopped at its row limit.{/if}
    </p>
  {/if}
</div>

<style>
  .frame {
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    min-width: 0;
  }
  .scroll {
    overflow: auto;
    max-height: 280px;
    max-width: 100%;
    overscroll-behavior: contain;
  }
  table {
    border-collapse: separate;
    border-spacing: 0;
    min-width: 100%;
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-variant-numeric: tabular-nums;
  }
  th {
    padding: 3px var(--mirno-space-3);
    text-align: left;
    white-space: nowrap;
    border-bottom: 1px solid var(--mirno-rule);
    max-width: 28ch;
    overflow: hidden;
    text-overflow: ellipsis;
    position: sticky;
    top: 0;
    background: var(--mirno-header-fill);
    color: var(--mirno-ink);
    font-weight: 600;
    border-bottom: 1px solid var(--mirno-edge);
  }
  tbody :global(tr:last-child td) {
    border-bottom: 0;
  }
  .note {
    margin: 0;
    padding: var(--mirno-space-1) var(--mirno-space-3);
    border-top: 1px solid var(--mirno-rule);
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
</style>
