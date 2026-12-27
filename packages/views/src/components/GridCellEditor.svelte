<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import type { GridController } from "../grid/controller.svelte";
  import type { OpenCell } from "../grid/editor.svelte";
  import { editorPlacement } from "../grid/window";
  import CellEditor from "./CellEditor.svelte";
  import ChoiceEditor from "./ChoiceEditor.svelte";

  interface Props {
    g: GridController;
    open: OpenCell;
    /** Where its row stands in the grid now. */
    row: number;
  }

  let { g, open, row }: Props = $props();

  const v = $derived(g.viewport);
  const isList = $derived(open.choices.length > 0);
  const place = $derived(
    editorPlacement({
      column: { start: v.starts[open.col] ?? 0, width: v.widthOf(open.col) },
      scrollLeft: v.scrollLeft,
      minWidth: isList ? defaults.grid.choicesMinPx : defaults.grid.editorMinPx,
      body: { width: v.bodyW, height: v.bodyH },
      gutter: v.gutter,
      rowTop: v.topOf(row),
      itemSize: g.rowHeight,
    }),
  );
  /** What both kinds of editor start with. */
  const start = $derived({
    column: g.columns[open.col]?.name ?? "column",
    row: g.rowNumber(open.row),
    text: open.text,
    isNull: open.isNull,
    canBeNull: open.canBeNull,
    edited: open.edited,
    upwards: place.upwards,
    onDone: (value: string | null, returnFocus: boolean) => g.editor.keep(value, returnFocus),
    onUndo: () => g.editor.undo(),
    onCancel: (returnFocus: boolean) => g.editor.close(returnFocus),
  });
</script>

<!-- A second row for the same cell, so the editor is in a cell for a screen reader too. -->
<div
  class="editor"
  role="row"
  aria-rowindex={open.row + 2}
  style:left="{place.left}px"
  style:width="{place.width}px"
  style:top={place.upwards ? "auto" : `${place.edge}px`}
  style:bottom={place.upwards ? `${place.edge}px` : "auto"}
>
  {#key open}
    <div role="gridcell" aria-colindex={open.col + 1}>
      {#if isList}
        <ChoiceEditor {...start} choices={open.choices} />
      {:else}
        <CellEditor {...start} isText={open.isText} />
      {/if}
    </div>
  {/key}
</div>

<style>
  .editor {
    position: absolute;
    z-index: 2;
  }
</style>
