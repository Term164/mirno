<script lang="ts">
  import type { RowChange } from "@mirno/contracts";
  import { displayCell } from "../format/cell";
  import { exact, inert } from "../format/inert";
  import {
    differsOnlyInSpaces,
    otherDifference,
    reviewCell,
    reviewColumns,
    staysAsItIs,
    type ValueWords,
  } from "../format/review";

  interface Props {
    rows: readonly RowChange[];
    words: ValueWords;
    /** Names the table for a screen reader. */
    label: string;
  }

  let { rows, words, label }: Props = $props();

  const columns = $derived(reviewColumns(rows, words));
  const firstAfter = $derived(columns.find((column) => column.role === "after"));
</script>

<table class="rows mirno-exact" aria-label={label}>
  <thead>
    <tr>
      {#each columns as column (column.id)}
        <th scope="col">{inert(column.header)}</th>
      {/each}
    </tr>
  </thead>
  <tbody>
    {#each rows as row, index (index)}
      {const other = $derived(words.same ? otherDifference(row, words.same) : null)}
      <tr>
        {#each columns as column (column.id)}
          {const cell = $derived(reviewCell(row, column))}
          {const shown = $derived(cell ? displayCell(cell) : null)}
          {const same = $derived(column.role === "after" && staysAsItIs(row, column.column))}
          <td
            class={[
              column.role,
              same && "same",
              shown?.kind === "null" && "null",
              !shown && "gone",
            ]}
          >
            {shown
              ? exact(shown.text)
              : column.role === "before"
                ? "No row"
                : "Row deleted"}{#if shown?.truncated && shown.description}<span class="cut">
                {shown.description}
              </span>{/if}{#if same}<span class="mirno-sr-only">
                (no change)
              </span>{/if}{#if column.role === "after" && differsOnlyInSpaces(row, column.column)}<span
                class="cut"
              >
                Only spaces differ
              </span>{/if}{#if other && column === firstAfter}<span class="cut">
                {inert(other)}
              </span>{/if}
          </td>
        {/each}
      </tr>
    {/each}
  </tbody>
</table>

<style>
  .rows {
    width: 100%;
    table-layout: fixed;
    overflow-wrap: anywhere;
    border-collapse: collapse;
    border-radius: var(--mirno-radius-control);
  }
  th {
    padding: var(--mirno-space-2) var(--mirno-space-3);
    background: var(--mirno-header-fill);
    color: var(--mirno-muted);
    font-weight: 600;
    text-align: left;
    vertical-align: bottom;
    white-space: pre-wrap;
  }
  td {
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-bottom: 1px solid var(--mirno-rule);
    font-family: var(--mirno-font-mono);
    vertical-align: top;
    white-space: pre-wrap;
  }
  .cut {
    display: block;
    color: var(--mirno-review);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .after {
    font-weight: 700;
  }
  .after.same {
    font-weight: 400;
    color: var(--mirno-muted);
  }
  .null,
  .gone {
    font-style: italic;
    color: var(--mirno-muted);
  }
</style>
