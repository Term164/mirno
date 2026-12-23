<script lang="ts">
  import { ArrowDown, ArrowUp, Pencil, X } from "@lucide/svelte";
  import { defaults, type ResultColumn, type TruncationReason } from "@mirno/contracts";
  import { alignmentFor, displayCell, formatCount, isMonoColumn } from "../format/cell";
  import { ScannedColumns } from "../format/infer";
  import { inert } from "../format/inert";
  import {
    scopeText,
    sortLabel as sortText,
    truncationText as truncationWording,
  } from "../grid/announce";
  import { GridController } from "../grid/controller.svelte";
  import { MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH, isSelected, viewRow } from "../grid/model";
  import type { GridEditing } from "../grid/edits.svelte";
  import type { RowSource } from "../grid/rows.svelte";
  import CellEditor from "./CellEditor.svelte";
  import CellInspector from "./CellInspector.svelte";

  interface Props {
    columns: readonly ResultColumn[];
    source: RowSource;
    /** Accessible name, such as "Weekly signups, version 2". */
    label: string;
    truncated?: TruncationReason | null;
    rowHeight?: number;
    /** Lets a person edit cells. The edits are kept by the caller and nothing is saved. */
    editing?: GridEditing | undefined;
  }

  let {
    columns,
    source,
    label,
    truncated = null,
    rowHeight = defaults.grid.rowHeightPx,
    editing = undefined,
  }: Props = $props();

  const uid = $props.id();
  const g = new GridController(() => ({ columns, source, rowHeight, editing }));
  g.install();

  const activeId = $derived(g.focusCell ? cellId(g.focusCell.row, g.focusCell.col) : undefined);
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
  const aligns = $derived(effective.map((c) => alignmentFor(c)));
  const mono = $derived(effective.map((c) => isMonoColumn(c)));

  function cellId(r: number, c: number): string {
    return `${uid}-r${r}-c${c}`;
  }

  /** A cell that is known to be read-only. Until the service answered, nothing is said. */
  function isLocked(c: number): true | undefined {
    const rules = editing?.rules;
    if (!rules) return undefined;
    return rules.kind === "readOnly" || rules.columns[c]?.readOnly !== null ? true : undefined;
  }

  /** Under the cell, or above it in the lower half, so that the whole editor can be seen. */
  const editorPlace = $derived.by(() => {
    if (!g.editor || g.editorRow === null) return null;
    const { col } = g.editor;
    const width = Math.min(g.bodyW, Math.max(g.widths[col] ?? 0, defaults.grid.editorMinPx));
    const left = Math.max(0, Math.min((g.starts[col] ?? 0) - g.scrollLeft, g.bodyW - width));
    const top = g.rows.offset + (g.editorRow - g.rows.first) * rowHeight;
    const below = top + rowHeight / 2 < g.bodyH / 2;
    return {
      left: g.gutter + left,
      width,
      upwards: !below,
      top: below ? `${top}px` : "auto",
      bottom: below ? "auto" : `${g.bodyH - top - rowHeight}px`,
    };
  });

  const scope = $derived(scopeText(source, truncated !== null));
  const sortLabel = $derived(g.sort ? sortText(g.sort, columns[g.sort.col]?.name ?? "column") : "");
  const truncationText = $derived(truncated ? truncationWording(truncated) : "");
</script>

<div class="wrap mirno-view">
  <div class="toolbar" role="group" aria-label="Loaded rows: sort and filter">
    <span class="scope-label">Loaded rows</span>
    <input
      class="filter"
      type="search"
      placeholder="Filter loaded rows"
      aria-label="Filter loaded rows"
      bind:value={g.filterInput}
      oninput={g.onFilterInput}
      onkeydown={(e) => {
        if (e.key === "Escape" && g.filterInput !== "") {
          e.stopPropagation();
          g.clearFilter();
        }
      }}
    />
    <select
      class="filter-col"
      aria-label="Filter column"
      bind:value={g.filterColumn}
      onchange={g.onFilterInput}
    >
      <option value={null}>All columns</option>
      {#each columns as column, i (column.id)}
        <option value={i}>{inert(column.name)}</option>
      {/each}
    </select>
    {#if g.sort}
      <button type="button" class="chip" onclick={() => g.clearSort()}>
        {sortLabel}
        <X size={14} aria-hidden="true" />
        <span class="mirno-sr-only">Clear sort</span>
      </button>
    {/if}
    <button
      type="button"
      class="copy-sheet"
      disabled={!g.bounds}
      title="Copies the selection with headers. Text that starts with = + - or @ gets an apostrophe so a spreadsheet cannot run it as a formula."
      onclick={() => void g.writeClipboard(g.copySelection(true, true))}
    >
      Copy for spreadsheets
    </button>
    <span class="scope" title={scope}>{scope}</span>
    {#if demoted.length > 0}
      <span class="scope" role="status">
        {demoted.join(", ")}
        {demoted.length === 1 ? "is" : "are"} no longer read as numbers or dates, because a later row
        is not.
      </span>
    {/if}
  </div>

  <div
    bind:this={g.gridElement}
    class="grid"
    role="grid"
    tabindex="0"
    aria-label={label}
    aria-rowcount={g.view.count + 1}
    aria-colcount={columns.length}
    aria-multiselectable="true"
    aria-activedescendant={activeId}
    aria-describedby="{uid}-help"
    aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown Alt+ArrowLeft Alt+ArrowRight Control+C Control+Alt+C{editing
      ? ' F2'
      : ''}"
    onkeydown={g.onKeyDown}
    oncopy={g.onCopy}
    onfocus={g.onFocusGrid}
  >
    <p id="{uid}-help" class="mirno-sr-only">
      {formatCount(g.view.count)} rows and {columns.length} columns. Arrow keys move between cells. Shift
      extends the selection. Control or Command with C copies exact tab separated values. Adding Alt copies
      for a spreadsheet. Alt with up or down arrow sorts the loaded rows by the current column. Alt with
      left or right arrow resizes the column. Enter inspects the value.
      {#if editing}F2 edits the value. An edit is not saved until a change is reviewed.{/if}
    </p>
    <div class="scroller" bind:this={g.scroller} onscroll={g.onScroll}>
      <div
        class="spacer"
        style:height="{g.rows.scrollHeight + g.headerH}px"
        style:width="{(g.starts[columns.length] ?? 0) + g.gutter}px"
      >
        <div class="layer" style:width="{g.clientW}px" style:height="{g.clientH}px">
          <div class="header" role="row" aria-rowindex={1} style:height="{g.headerH}px">
            <div class="gutter head-gutter" role="columnheader" style:width="{g.gutter}px">
              <span class="mirno-sr-only">Row number</span>
            </div>
            <div class="header-cells" role="presentation" style:left="{g.gutter}px">
              {#each { length: g.cols.end - g.cols.first } as _, k (k)}
                {const c = $derived(g.cols.first + k)}
                {const column = $derived(columns[c])}
                {#if column}
                  <div
                    class={["hcell", aligns[c] === "end" && "end"]}
                    role="columnheader"
                    aria-colindex={c + 1}
                    aria-sort={g.sort?.col === c
                      ? g.sort.direction === "asc"
                        ? "ascending"
                        : "descending"
                      : "none"}
                    style:left="{(g.starts[c] ?? 0) - g.scrollLeft}px"
                    style:width="{g.widths[c] ?? g.defaultWidth}px"
                  >
                    <button
                      type="button"
                      class="hbtn"
                      tabindex="-1"
                      title="{inert(column.name)} · {inert(column.databaseType)}. Sort loaded rows."
                      onclick={() => g.applySort(c)}
                    >
                      <span class="hname">{inert(column.name)}</span>
                      {#if g.sort?.col === c}
                        {#if g.sort.direction === "asc"}<ArrowUp
                            size={14}
                            aria-hidden="true"
                          />{:else}<ArrowDown size={14} aria-hidden="true" />{/if}
                      {/if}
                    </button>
                    <div
                      class="resize"
                      role="separator"
                      aria-orientation="vertical"
                      aria-label="Resize {inert(column.name)}"
                      aria-valuenow={g.widths[c] ?? g.defaultWidth}
                      aria-valuemin={MIN_COLUMN_WIDTH}
                      aria-valuemax={MAX_COLUMN_WIDTH}
                      onpointerdown={(e) => g.startResize(e, c)}
                      ondblclick={() => g.fitColumn(c)}
                    ></div>
                  </div>
                {/if}
              {/each}
            </div>
          </div>

          <div
            class="body"
            role="presentation"
            onpointerdown={g.onBodyPointerDown}
            ondblclick={g.onBodyDoubleClick}
            style:top="{g.headerH}px"
            style:height="{g.bodyH}px"
          >
            {#each { length: g.rows.end - g.rows.first } as _, i (g.rows.first + i)}
              {const r = $derived(g.rows.first + i)}
              <div
                class="row"
                role="row"
                aria-rowindex={r + 2}
                style:top="{g.rows.offset + i * rowHeight}px"
                style:height="{rowHeight}px"
              >
                <div
                  class="gutter row-gutter"
                  role="rowheader"
                  style:width="{g.gutter}px"
                  data-rowhead=""
                  data-r={r}
                >
                  {formatCount(viewRow(g.view, r) + 1)}
                </div>
                <div class="cells" role="presentation" style:left="{g.gutter}px">
                  {#each { length: g.cols.end - g.cols.first } as _, k (k)}
                    {const c = $derived(g.cols.first + k)}
                    {#if columns[c]}
                      {const value = $derived(g.cellAt({ row: r, col: c }))}
                      {const shown = $derived(value.cell ? displayCell(value.cell) : null)}
                      {const before = $derived(
                        value.edited && value.stored ? displayCell(value.stored).text : null,
                      )}
                      <div
                        id={cellId(r, c)}
                        class={[
                          "cell",
                          shown?.kind ?? "loading",
                          aligns[c] === "end" && "end",
                          mono[c] && shown?.kind !== "null" && shown?.kind !== "empty" && "mono",
                          isSelected(g.bounds, r, c) && "selected",
                          g.focusCell?.row === r && g.focusCell?.col === c && "active",
                          before !== null && "edited",
                        ]}
                        role="gridcell"
                        aria-colindex={c + 1}
                        aria-selected={isSelected(g.bounds, r, c)}
                        aria-readonly={isLocked(c)}
                        title={before === null
                          ? (shown?.description ?? undefined)
                          : `Edited, not saved. The database has ${before}`}
                        style:left="{(g.starts[c] ?? 0) - g.scrollLeft}px"
                        style:width="{g.widths[c] ?? g.defaultWidth}px"
                        data-cell=""
                        data-r={r}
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
                        {:else}
                          <span class="text">Loading</span>
                        {/if}
                      </div>
                    {/if}
                  {/each}
                </div>
              </div>
            {/each}
            {#if g.view.count === 0 && g.filterApplied.trim() !== ""}
              <p class="empty">No loaded rows match this filter.</p>
            {/if}
            {#if g.editor && editorPlace}
              <div
                class="editor"
                style:left="{editorPlace.left}px"
                style:width="{editorPlace.width}px"
                style:top={editorPlace.top}
                style:bottom={editorPlace.bottom}
              >
                {#key g.editor}
                  <CellEditor
                    column={columns[g.editor.col]?.name ?? "column"}
                    row={g.editor.row + 1}
                    text={g.editor.text}
                    isNull={g.editor.isNull}
                    canBeNull={g.editor.canBeNull}
                    isText={g.editor.isText}
                    edited={g.editor.edited}
                    upwards={editorPlace.upwards}
                    onDone={(value, returnFocus) => g.keepEdit(value, returnFocus)}
                    onUndo={() => g.undoEdit()}
                    onCancel={(returnFocus) => g.closeEditor(returnFocus)}
                  />
                {/key}
              </div>
            {/if}
          </div>
        </div>
      </div>
    </div>
  </div>

  {#if g.inspecting && g.focusCell}
    {const col = $derived(columns[g.focusCell.col])}
    {const value = $derived(g.cellAt(g.focusCell))}
    {#if col}
      <CellInspector
        column={col}
        cell={value.cell}
        stored={value.edited ? value.stored : undefined}
        row={viewRow(g.view, g.focusCell.row) + 1}
        onClose={() => {
          g.closeInspector();
        }}
      />
    {/if}
  {/if}

  {#if g.refusal !== null}
    <p class="refusal">{g.refusal}</p>
  {/if}
  {#if truncated}
    <p class="truncation" role="status"><strong>{truncationText}</strong></p>
  {/if}
  <p class="mirno-sr-only" role="status" aria-live="polite">{g.announcement}</p>
</div>

<style>
  .wrap {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-variant-numeric: tabular-nums;
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-1) var(--mirno-space-3);
    border-bottom: 1px solid var(--mirno-rule);
    min-height: 32px;
    flex: none;
    flex-wrap: wrap;
  }
  .scope-label {
    font-weight: 600;
    white-space: nowrap;
  }
  .copy-sheet {
    min-height: var(--mirno-hit);
    padding: 0 var(--mirno-space-2);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    white-space: nowrap;
  }
  .copy-sheet:disabled {
    color: var(--mirno-muted);
    cursor: not-allowed;
  }
  .filter,
  .filter-col {
    min-height: var(--mirno-hit);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font: inherit;
    padding: 0 var(--mirno-space-2);
  }
  .filter {
    width: 180px;
  }
  .filter-col {
    max-width: 150px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: var(--mirno-hit);
    padding: 0 var(--mirno-space-2);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-selected);
    color: var(--mirno-ink);
    font: inherit;
    cursor: pointer;
    white-space: nowrap;
  }
  .scope {
    flex: 1 1 16ch;
    min-width: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  input:focus-visible,
  select:focus-visible,
  button:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
  .grid {
    display: grid;
    position: relative;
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
  .spacer {
    position: relative;
  }
  .layer {
    position: sticky;
    top: 0;
    left: 0;
    overflow: hidden;
  }
  .header {
    position: absolute;
    left: 0;
    right: 0;
    top: 0;
    background: var(--mirno-header-fill);
    border-bottom: 1px solid var(--mirno-rule);
    z-index: 2;
  }
  .header-cells {
    position: absolute;
    top: 0;
    bottom: 0;
    right: 0;
    overflow: hidden;
  }
  .hcell {
    position: absolute;
    top: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    box-sizing: border-box;
    padding: 0 var(--mirno-space-3);
    font-weight: 600;
    color: var(--mirno-muted);
  }
  .hcell.end {
    justify-content: flex-end;
  }
  .hbtn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    min-height: var(--mirno-hit);
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    font-weight: 600;
    cursor: pointer;
  }
  .hname {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hbtn:hover {
    color: var(--mirno-ink);
  }
  .resize {
    position: absolute;
    top: 0;
    bottom: 0;
    right: -4px;
    width: 9px;
    cursor: col-resize;
    z-index: 3;
    touch-action: none;
  }
  .resize::after {
    content: "";
    position: absolute;
    left: 4px;
    top: 6px;
    bottom: 6px;
    width: 1px;
    background: var(--mirno-rule);
  }
  .resize:hover::after {
    background: var(--mirno-accent);
    width: 2px;
  }
  .gutter {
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
  .head-gutter {
    background: var(--mirno-header-fill);
    z-index: 3;
  }
  .body {
    position: absolute;
    left: 0;
    right: 0;
    /* Hidden content could still be scrolled by typing in the editor, which would shift every row. */
    overflow: clip;
  }
  .editor {
    position: absolute;
    z-index: 2;
  }
  .row {
    position: absolute;
    left: 0;
    right: 0;
    border-bottom: 1px solid var(--mirno-rule);
    box-sizing: border-box;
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
  .refusal {
    flex: none;
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-top: 1px solid var(--mirno-rule);
    color: var(--mirno-ink);
    font-size: var(--mirno-text-meta);
  }
  .cell.active {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: -2px;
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
