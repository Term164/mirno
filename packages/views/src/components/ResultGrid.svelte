<script lang="ts">
  import {
    defaults,
    type ExportFormat,
    type ResultColumn,
    type SavedFile,
    type TruncationReason,
  } from "@mirno/contracts";
  import { alignmentFor, formatCount, isMonoColumn } from "../format/cell";
  import { ScannedColumns } from "../format/infer";
  import { truncationText } from "../grid/announce";
  import { GridController } from "../grid/controller.svelte";
  import type { GridEditing } from "../grid/edits.svelte";
  import { keyHelp, keyShortcuts } from "../grid/keys";
  import { cellMenuItems } from "../grid/menu";
  import { viewRow, type CellPosition } from "../grid/model";
  import type { RowSource } from "../grid/rows.svelte";
  import type { WholeTable } from "../grid/whole";
  import CellInspector from "./CellInspector.svelte";
  import GridCellEditor from "./GridCellEditor.svelte";
  import GridHeader from "./GridHeader.svelte";
  import GridMenu from "./GridMenu.svelte";
  import GridRow from "./GridRow.svelte";
  import GridToolbar from "./GridToolbar.svelte";

  interface Props {
    columns: readonly ResultColumn[];
    source: RowSource;
    /** Accessible name, such as "Weekly signups, version 2". */
    label: string;
    truncated?: TruncationReason | null;
    rowHeight?: number;
    /** Lets a person edit cells. The edits are kept by the caller and nothing is saved. */
    editing?: GridEditing | undefined;
    /**
     * Fetches the whole value of a cell that arrived as a preview: the row as the result counts
     * it, and the column. Without it the inspector says the preview is all there is.
     */
    loadFull?: ((row: number, column: number) => Promise<string>) | undefined;
    /**
     * Saves every row of the result as a file. Null when the person changed their mind. Without it
     * there is no Export button.
     */
    save?: ((format: ExportFormat) => Promise<SavedFile | null>) | undefined;
    /** Rows are still coming in, or never all came, so they cannot be saved. */
    unfinished?: boolean;
    /** The rows are a part of a table. Sorting and filtering then ask for other rows of it. */
    whole?: WholeTable | undefined;
    /** Shows a row with the rows of other tables that it is connected to. */
    onFollow?: ((row: number) => void) | undefined;
  }

  let {
    columns,
    source,
    label,
    truncated = null,
    rowHeight = defaults.grid.rowHeightPx,
    editing = undefined,
    loadFull = undefined,
    save = undefined,
    unfinished = false,
    whole = undefined,
    onFollow = undefined,
  }: Props = $props();

  const uid = $props.id();
  const g = new GridController({
    get columns() {
      return columns;
    },
    get source() {
      return source;
    },
    get rowHeight() {
      return rowHeight;
    },
    get editing() {
      return editing;
    },
    get whole() {
      return whole;
    },
    get onFollow() {
      return onFollow;
    },
  });
  g.install();
  const v = g.viewport;

  const idOf = (row: number, col: number): string => `${uid}-r${row}-c${col}`;

  // Computed columns have no declared type, so what they hold is read from the loaded values.
  const ownTypes = new ScannedColumns();
  const scanned = $derived(source.types ?? ownTypes);
  const effective = $derived.by(() => {
    void source.revision;
    void source.rowCount;
    return scanned.read(columns, source);
  });
  const demoted = $derived.by(() => {
    void effective;
    return scanned.demoted();
  });
  const atEnd = $derived(effective.map((column) => alignmentFor(column) === "end"));
  const mono = $derived(effective.map((column) => isMonoColumn(column)));

  /** What went wrong or is missing after a copy or an export. It stays until the next one. */
  let caveat = $state.raw<{ source: RowSource; text: string } | null>(null);
  const caveatText = $derived(caveat?.source === source ? caveat.text : "");

  /** The request for the whole value of one cell, when the caller can make it. */
  function fullOf(at: CellPosition): (() => Promise<string>) | undefined {
    if (!loadFull) return undefined;
    const row = viewRow(g.view, at.row);
    return () => loadFull(row, at.col);
  }
</script>

<div class="wrap mirno-view">
  <GridToolbar
    {g}
    truncated={truncated !== null}
    {save}
    {unfinished}
    onCaveat={(of, text) => (caveat = { source: of, text })}
  />

  <div
    bind:this={g.gridElement}
    class="grid"
    role="grid"
    tabindex="0"
    aria-label={label}
    aria-rowcount={g.view.count + 1}
    aria-colcount={columns.length}
    aria-multiselectable="true"
    aria-activedescendant={g.focus ? idOf(g.focus.row, g.focus.col) : undefined}
    aria-describedby="{uid}-help"
    aria-keyshortcuts={keyShortcuts(g.abilities)}
    onkeydown={g.onKeyDown}
    oncopy={g.onCopy}
    onfocus={g.onFocusGrid}
  >
    <p id="{uid}-help" class="mirno-sr-only">
      {formatCount(g.view.count)} rows and {columns.length} columns. {keyHelp(g.abilities)}
    </p>
    <div class="scroller" bind:this={v.scroller} onscroll={g.onScroll}>
      <div
        class="spacer"
        style:height="{v.rows.scrollHeight + v.headerH}px"
        style:width="{(v.starts[columns.length] ?? 0) + v.gutter}px"
      >
        <div class="layer" style:width="{v.width}px" style:height="{v.height}px">
          <GridHeader {g} {atEnd} />
          <div
            class="body"
            role="presentation"
            onpointerdown={g.onBodyPointerDown}
            onclick={g.onBodyClick}
            ondblclick={g.onBodyDoubleClick}
            oncontextmenu={g.onBodyContextMenu}
            style:top="{v.headerH}px"
            style:height="{v.bodyH}px"
          >
            {#each { length: v.rows.end - v.rows.first } as _, i (v.rows.first + i)}
              <GridRow
                {g}
                row={v.rows.first + i}
                top={v.rows.offset + i * rowHeight}
                {atEnd}
                {mono}
                {idOf}
              />
            {/each}
            {#if g.view.count === 0 && g.arranged.here.filter}
              <p class="empty">No loaded rows match this filter.</p>
            {/if}
            {#if g.editor.open && g.editor.openRow !== null}
              <GridCellEditor {g} open={g.editor.open} row={g.editor.openRow} />
            {/if}
          </div>
        </div>
      </div>
    </div>
  </div>

  {#if g.inspecting && g.focus}
    {const at = $derived(g.focus)}
    {const column = $derived(columns[at.col])}
    {const value = $derived(g.editor.cellAt(at))}
    {#if column}
      <CellInspector
        {column}
        cell={value.cell}
        stored={value.edited ? value.stored : undefined}
        row={g.rowNumber(viewRow(g.view, at.row))}
        loadFull={value.edited ? undefined : fullOf(at)}
        onClose={() => g.closeInspector()}
      />
    {/if}
  {/if}

  {#if g.menu}
    <GridMenu
      x={g.menu.x}
      y={g.menu.y}
      label="Cell"
      items={cellMenuItems(g, g.menu.at)}
      onClose={() => g.closeMenu()}
    />
  {/if}

  {#if caveatText !== ""}
    <p class="refusal" role="alert">{caveatText}</p>
  {/if}
  {#if g.editor.refusal !== null}
    <p class="refusal">{g.editor.refusal}</p>
  {/if}
  {#if demoted.length > 0}
    <p class="refusal" role="status">
      {demoted.join(", ")}
      {demoted.length === 1 ? "is" : "are"} no longer read as numbers or dates, because a later row is
      not.
    </p>
  {/if}
  {#if truncated}
    <p class="truncation" role="status"><strong>{truncationText(truncated)}</strong></p>
  {/if}
  <p class="mirno-sr-only" role="status" aria-live="polite">{g.announcer.spoken}</p>
</div>

<style>
  .wrap {
    display: flex;
    flex-direction: column;
    min-height: 0;
    /* A long toolbar gives way instead of widening the pane. */
    min-width: 0;
    height: 100%;
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-variant-numeric: tabular-nums;
  }
  .grid {
    display: grid;
    position: relative;
    /* Its layers are its own, so none of them covers a menu. */
    isolation: isolate;
    flex: 1;
    min-height: 0;
    outline: none;
  }
  /* Lies over the header and the rows, which would cover an outline of the grid itself. */
  .grid:focus-visible::after {
    content: "";
    position: absolute;
    inset: 0;
    z-index: 4;
    border: var(--mirno-ring) solid var(--mirno-focus);
    pointer-events: none;
  }
  .scroller {
    position: absolute;
    inset: 0;
    overflow: auto;
    overscroll-behavior: contain;
  }
  /*
   * As large as the rows and columns, and never smaller than the scroller. It cuts the layer off,
   * which is sized by the last measurement and must not make the scroller overflow by itself.
   */
  .spacer {
    position: relative;
    min-width: 100%;
    min-height: 100%;
    overflow: clip;
  }
  .layer {
    position: sticky;
    top: 0;
    left: 0;
    overflow: hidden;
  }
  /* The column of row numbers, which the header and every row have a part of. */
  .grid :global(.gutter) {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    box-sizing: border-box;
    padding: 0 var(--mirno-space-2);
    text-align: right;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    background: var(--mirno-surface);
    border-right: 1px solid var(--mirno-rule);
    display: flex;
    align-items: center;
    justify-content: flex-end;
    z-index: 1;
    user-select: none;
  }
  .body {
    position: absolute;
    left: 0;
    right: 0;
    /* Hidden content could still be scrolled by typing in the editor, which would shift every row. */
    overflow: clip;
  }
  .refusal {
    flex: none;
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-top: 1px solid var(--mirno-rule);
    color: var(--mirno-ink);
    font-size: var(--mirno-text-meta);
  }
  .empty {
    margin: var(--mirno-space-5) var(--mirno-space-4);
    color: var(--mirno-muted);
  }
  .truncation {
    flex: none;
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-top: 3px solid var(--mirno-review);
    color: var(--mirno-ink);
    background: var(--mirno-review-wash);
    font-size: var(--mirno-text-meta);
  }
</style>
