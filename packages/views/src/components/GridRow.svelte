<script lang="ts">
  import { ArrowRight, ChevronDown, Pencil } from "@lucide/svelte";
  import { displayCell, formatCount } from "../format/cell";
  import type { GridController } from "../grid/controller.svelte";
  import { isSelected, viewRow } from "../grid/model";

  interface Props {
    g: GridController;
    /** Its place in the grid as it is sorted and filtered. */
    row: number;
    top: number;
    /** Columns whose values stand on the right. */
    atEnd: readonly boolean[];
    /** Columns whose values are written in the code face. */
    mono: readonly boolean[];
    /** The id of an element for a cell, so that the grid can name the one in use. */
    idOf: (row: number, col: number) => string;
  }

  let { g, row, top, atEnd, mono, idOf }: Props = $props();

  const v = $derived(g.viewport);
</script>

<div
  class="row"
  role="row"
  aria-rowindex={row + 2}
  style:top="{top}px"
  style:height="{g.rowHeight}px"
>
  <div class="gutter" role="rowheader" style:width="{v.gutter}px" data-rowhead="" data-r={row}>
    <span class="number">{formatCount(g.rowNumber(viewRow(g.view, row)))}</span>
    {#if g.canFollow}
      <!-- For the pointer. The keyboard follows the row in use with Alt and Enter. -->
      <span
        class={["follow", g.focus?.row === row && "here"]}
        data-follow={row}
        data-r={row}
        title="Follow this row"
        aria-hidden="true"
      >
        <ArrowRight size={14} />
      </span>
    {/if}
  </div>
  <div class="cells" role="presentation" style:left="{v.gutter}px">
    {#each { length: v.cols.end - v.cols.first } as _, k (k)}
      {const c = $derived(v.cols.first + k)}
      {#if g.columns[c]}
        {const value = $derived(g.editor.cellAt({ row, col: c }))}
        {const shown = $derived(value.cell ? displayCell(value.cell) : null)}
        {const before = $derived(
          value.edited && value.stored ? displayCell(value.stored).text : null,
        )}
        {const selected = $derived(isSelected(g.bounds, row, c))}
        {const active = $derived(g.isFocus(row, c))}
        <div
          id={idOf(row, c)}
          class={[
            "cell",
            shown?.kind ?? "loading",
            atEnd[c] && "end",
            mono[c] && shown?.kind !== "null" && shown?.kind !== "empty" && "mono",
            selected && "selected",
            active && "active",
            before !== null && "edited",
          ]}
          role="gridcell"
          aria-colindex={c + 1}
          aria-selected={selected}
          aria-readonly={g.editor.isLocked(c) || undefined}
          title={before === null
            ? (shown?.description ?? undefined)
            : `Edited, not saved. The database has ${before}`}
          style:left="{v.leftOf(c)}px"
          style:width="{v.widthOf(c)}px"
          data-cell=""
          data-r={row}
          data-c={c}
        >
          {#if shown}
            {#if before !== null}
              <Pencil class="mark" size={12} aria-hidden="true" />
            {/if}
            <span class="text">{shown.text}</span>
            {#if shown.truncated}
              <span class="trunc" aria-hidden="true">…</span>
              <span class="mirno-sr-only">(truncated)</span>
            {/if}
            {#if before !== null}
              <span class="mirno-sr-only">(edited, was {before})</span>
            {/if}
            {#if active && g.editor.choicesOf(c).length > 0}
              <!-- For the pointer. The keyboard opens the same list with the edit key. -->
              <span class="choose" data-choose="" title="Pick a value" aria-hidden="true">
                <ChevronDown size={14} />
              </span>
            {/if}
          {:else}
            <span class="text">Loading</span>
          {/if}
        </div>
      {/if}
    {/each}
  </div>
</div>

<style>
  .row {
    position: absolute;
    left: 0;
    right: 0;
    border-bottom: 1px solid var(--mirno-rule);
    box-sizing: border-box;
  }
  /* Beside the number of the row under the pointer, and of the row in use. */
  .follow {
    position: absolute;
    inset: 0 auto 0 0;
    display: flex;
    align-items: center;
    justify-content: center;
    width: var(--mirno-hit);
    background: var(--mirno-surface);
    color: var(--mirno-accent);
    cursor: pointer;
    opacity: 0;
  }
  .follow.here,
  .row:hover .follow {
    opacity: 1;
  }
  .cells {
    position: absolute;
    top: 0;
    bottom: 0;
    right: 0;
    overflow: hidden;
  }
  .cell {
    position: absolute;
    top: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    box-sizing: border-box;
    padding: 0 var(--mirno-space-3);
    white-space: nowrap;
    overflow: hidden;
    user-select: none;
  }
  .cell.end {
    justify-content: flex-end;
  }
  .cell.mono {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  .cell .text {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .choose {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    align-self: stretch;
    width: var(--mirno-hit);
    margin: 0 calc(-1 * var(--mirno-space-2)) 0 auto;
    color: var(--mirno-muted);
    cursor: pointer;
  }
  .choose:hover {
    color: var(--mirno-ink);
  }
  .cell.null .text {
    font-style: italic;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  .cell.empty .text {
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
  }
  .cell.loading .text {
    color: var(--mirno-muted);
  }
  .cell.unsupported .text,
  .cell.binary .text {
    color: var(--mirno-muted);
  }
  .trunc {
    flex: none;
    margin-left: 2px;
    padding: 0 3px;
    border: 1px solid var(--mirno-review);
    border-radius: 3px;
    color: var(--mirno-review);
    font-size: var(--mirno-text-meta);
    line-height: 14px;
  }
  .cell.selected {
    background: var(--mirno-selected);
  }
  /* The mark and the words say it too, so the colour is never alone. */
  .cell.edited {
    gap: var(--mirno-space-1);
    background: var(--mirno-review-wash);
    box-shadow: inset 3px 0 0 var(--mirno-review);
  }
  .cell.edited.selected {
    background: var(--mirno-selected);
  }
  .cell :global(.mark) {
    flex: none;
    color: var(--mirno-review);
  }
  .cell.active {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: -2px;
  }
</style>
