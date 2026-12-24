<script lang="ts">
  import {
    ArrowDown,
    ArrowUp,
    ChevronDown,
    Copy,
    Download,
    Pencil,
    Search,
    X,
  } from "@lucide/svelte";
  import {
    defaults,
    toServiceError,
    type ExportFormat,
    type ResultColumn,
    type SavedFile,
    type TruncationReason,
  } from "@mirno/contracts";
  import { alignmentFor, displayCell, formatCount, isMonoColumn } from "../format/cell";
  import { ScannedColumns } from "../format/infer";
  import { inert } from "../format/inert";
  import { isComposing } from "../keys";
  import {
    COPY_INCOMPLETE,
    deleteLabel,
    savedCaveat,
    savedNotice,
    scopeLabel,
    scopeText,
    sortLabel as sortText,
    truncationText as truncationWording,
  } from "../grid/announce";
  import { GridController } from "../grid/controller.svelte";
  import { editorPlacement, itemTop } from "../grid/window";
  import { EDIT_KEY, keyHelp, keyShortcuts } from "../grid/keys";
  import {
    MAX_COLUMN_WIDTH,
    MIN_COLUMN_WIDTH,
    isSelected,
    viewRow,
    type CellPosition,
  } from "../grid/model";
  import type { GridEditing } from "../grid/edits.svelte";
  import type { RowSource } from "../grid/rows.svelte";
  import type { WholeTable } from "../grid/whole";
  import CellEditor from "./CellEditor.svelte";
  import ChoiceEditor from "./ChoiceEditor.svelte";
  import CellInspector from "./CellInspector.svelte";
  import GridMenu, { type GridMenuItem } from "./GridMenu.svelte";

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
  }: Props = $props();

  const uid = $props.id();
  const g = new GridController(() => ({ columns, source, rowHeight, editing, whole }));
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

  const editorPlace = $derived.by(() => {
    if (!g.editor || g.editorRow === null) return null;
    const { col } = g.editor;
    return editorPlacement({
      column: { start: g.starts[col] ?? 0, width: g.widths[col] ?? 0 },
      scrollLeft: g.scrollLeft,
      minWidth:
        g.editor.choices.length > 0 ? defaults.grid.choicesMinPx : defaults.grid.editorMinPx,
      body: { width: g.bodyW, height: g.bodyH },
      gutter: g.gutter,
      rowTop: itemTop(g.rows, g.editorRow, rowHeight),
      itemSize: rowHeight,
    });
  });

  /** What both kinds of editor start with. */
  const editorProps = $derived.by(() => {
    const { editor } = g;
    if (!editor || !editorPlace) return null;
    return {
      column: columns[editor.col]?.name ?? "column",
      row: g.rowNumber(editor.row),
      text: editor.text,
      isNull: editor.isNull,
      canBeNull: editor.canBeNull,
      edited: editor.edited,
      upwards: editorPlace.upwards,
      onDone: (value: string | null, returnFocus: boolean) => g.keepEdit(value, returnFocus),
      onUndo: () => g.undoEdit(),
      onCancel: (returnFocus: boolean) => g.closeEditor(returnFocus),
    };
  });

  const scope = $derived(scopeText(source, truncated !== null));
  const filtering = $derived(g.filterApplied.trim() !== "");
  /** Below a part of a table the caller says which rows these are. */
  const scopeShort = $derived(
    whole ? null : scopeLabel(source, truncated !== null, filtering ? g.view.count : null),
  );

  /** The request for the whole value of one cell, when the caller can make it. */
  function fullOf(at: CellPosition): (() => Promise<string>) | undefined {
    if (!loadFull) return undefined;
    const row = viewRow(g.view, at.row);
    return () => loadFull(row, at.col);
  }

  const mod = /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "") ? "⌘" : "Ctrl+";
  const menuItems = $derived.by((): GridMenuItem[] => {
    const { menu } = g;
    if (!menu) return [];
    const { at } = menu;
    const many =
      g.bounds !== null && (g.bounds.top !== g.bounds.bottom || g.bounds.left !== g.bounds.right);
    const name = columns[at.col]?.name ?? "column";
    const items: GridMenuItem[] = [
      { label: "Copy value", run: () => void g.writeClipboard(g.copyCell(at)) },
      { label: "Copy row", run: () => void g.writeClipboard(g.copyRow(at, false)) },
      { label: "Copy row with headers", run: () => void g.writeClipboard(g.copyRow(at, true)) },
    ];
    if (many) {
      items.push(
        {
          label: "Copy selection",
          keys: `${mod}C`,
          group: true,
          run: () => void g.writeClipboard(g.copySelection(false)),
        },
        {
          label: "Copy selection for spreadsheets",
          run: () => void g.writeClipboard(g.copySelection(true, true)),
        },
      );
    }
    items.push({ label: "Inspect value", keys: "Enter", group: true, run: () => g.inspect(at) });
    if (editing) items.push({ label: "Edit value", keys: EDIT_KEY, run: () => g.edit(at) });
    items.push(
      {
        label: `Sort by ${inert(name)}, ascending`,
        group: true,
        run: () => g.applySort(at.col, "asc"),
      },
      { label: `Sort by ${inert(name)}, descending`, run: () => g.applySort(at.col, "desc") },
    );
    if (editing?.onDelete)
      items.push({
        label: deleteLabel(g.selectedRows),
        group: true,
        run: () => g.deleteRows(),
      });
    return items;
  });

  const FORMATS: { format: ExportFormat; label: string }[] = [
    { format: "csv", label: "Save as CSV…" },
    { format: "spreadsheetCsv", label: "Save as CSV for spreadsheets…" },
    { format: "json", label: "Save as JSON…" },
  ];
  let exportButton = $state<HTMLButtonElement>();
  let exportMenu = $state.raw<{ x: number; y: number } | null>(null);
  let saving = $state(false);
  /** What went wrong or is missing after a copy or an export. It stays until the next one. */
  let caveat = $state.raw<{ source: RowSource; text: string } | null>(null);
  const caveatText = $derived(caveat?.source === source ? caveat.text : "");
  const loading = $derived(source.loadedCount < source.rowCount);

  function toggleExport(): void {
    if (exportMenu || !exportButton) {
      exportMenu = null;
      return;
    }
    const rect = exportButton.getBoundingClientRect();
    exportMenu = { x: rect.left, y: rect.bottom };
  }

  function closeExport(): void {
    exportMenu = null;
    exportButton?.focus();
  }

  async function copyTable(): Promise<void> {
    const copied = g.copyTable();
    caveat = copied?.incomplete ? { source, text: COPY_INCOMPLETE } : null;
    await g.writeClipboard(copied);
  }

  async function saveAs(format: ExportFormat): Promise<void> {
    if (!save || saving) return;
    saving = true;
    caveat = null;
    const from = source;
    try {
      const file = await save(format);
      if (!file) return;
      const text = savedCaveat(file, whole ? "table" : truncated !== null ? "query" : null);
      caveat = { source: from, text };
      const notice = savedNotice(file);
      g.tell(`${notice}. ${text}`.trim(), notice);
    } catch (error) {
      caveat = { source: from, text: toServiceError(error).message };
    } finally {
      saving = false;
    }
  }

  const sortLabel = $derived(
    g.shownSort ? sortText(g.shownSort, columns[g.shownSort.col]?.name ?? "column") : "",
  );
  const filterLabel = $derived(whole ? "Filter the table" : "Filter loaded rows");
  const truncationText = $derived(truncated ? truncationWording(truncated) : "");
</script>

<div class="wrap mirno-view">
  <div class="toolbar" role="group" aria-label="{whole ? 'Table' : 'Loaded rows'}: sort and filter">
    <input
      class="filter"
      type="search"
      placeholder={filterLabel}
      aria-label={filterLabel}
      bind:value={g.filterInput}
      oninput={g.onFilterInput}
      onkeydown={(e) => {
        if (e.key === "Enter" && !isComposing(e)) g.search();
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
      onchange={g.onFilterColumn}
    >
      <option value={null}>All columns</option>
      {#each columns as column, i (column.id)}
        {#if !whole || whole.columns.includes(column.name)}
          <option value={i}>{inert(column.name)}</option>
        {/if}
      {/each}
    </select>
    {#if g.filterWaits}
      <button
        type="button"
        class="tool"
        aria-label="Search"
        title="Search the table"
        onclick={() => g.search()}
      >
        <Search size={14} aria-hidden="true" />
      </button>
    {/if}
    {#if g.shownSort}
      <button
        type="button"
        class="chip"
        title="{sortLabel}. Clear sort."
        onclick={() => g.clearSort()}
      >
        <span class="chip-text">{sortLabel}</span>
        <X size={14} aria-hidden="true" />
        <span class="mirno-sr-only">Clear sort</span>
      </button>
    {/if}
    <span class="gap"></span>
    <!-- Read out by the live region below, so it is not announced twice. -->
    <span
      class={["scope", g.notice !== "" && "said"]}
      title={g.notice === "" && !whole ? scope : undefined}
    >
      {g.notice === "" ? scopeShort : g.notice}
    </span>
    <button
      type="button"
      class="tool"
      disabled={g.view.count === 0 || loading}
      title="Copies all rows shown here with headers, to paste into a spreadsheet. Text that starts with = + - or @ gets an apostrophe so it cannot run as a formula."
      onclick={() => void copyTable()}
    >
      <Copy size={14} aria-hidden="true" />
      {whole ? "Copy rows" : "Copy table"}
    </button>
    {#if save}
      <button
        bind:this={exportButton}
        type="button"
        class="tool"
        aria-haspopup="menu"
        aria-expanded={exportMenu !== null}
        disabled={unfinished || saving}
        title={whole
          ? "Saves the rows shown here. Edits are left out."
          : "Saves every row as the query returned it. Sorting, filters and edits here are left out."}
        onclick={toggleExport}
      >
        <Download size={14} aria-hidden="true" /> Export
      </button>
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
    aria-keyshortcuts={keyShortcuts(editing !== undefined)}
    onkeydown={g.onKeyDown}
    oncopy={g.onCopy}
    onfocus={g.onFocusGrid}
  >
    <p id="{uid}-help" class="mirno-sr-only">
      {formatCount(g.view.count)} rows and {columns.length} columns. {keyHelp(
        editing !== undefined,
      )}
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
                    aria-sort={g.shownSort?.col === c
                      ? g.shownSort.direction === "asc"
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
                      title="{inert(column.name)} · {inert(column.databaseType)}. Sort {whole
                        ? 'the table'
                        : 'loaded rows'}."
                      onclick={() => g.applySort(c)}
                    >
                      <span class="hline">
                        <span class="hname">{inert(column.name)}</span>
                        {#if g.shownSort?.col === c}
                          {#if g.shownSort.direction === "asc"}<ArrowUp
                              size={14}
                              aria-hidden="true"
                            />{:else}<ArrowDown size={14} aria-hidden="true" />{/if}
                        {/if}
                      </span>
                      {#if g.hasTypes}
                        <span class="htype">{inert(column.databaseType)}</span>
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
            onclick={g.onBodyClick}
            ondblclick={g.onBodyDoubleClick}
            oncontextmenu={g.onBodyContextMenu}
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
                  {formatCount(g.rowNumber(viewRow(g.view, r)))}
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
                          {#if g.focusCell?.row === r && g.focusCell.col === c && g.choicesOf(c).length > 0}
                            <!-- For the pointer. The keyboard opens the same list with the edit key. -->
                            <span
                              class="choose"
                              data-choose=""
                              title="Pick a value"
                              aria-hidden="true"
                            >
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
            {/each}
            {#if g.view.count === 0 && g.filterApplied.trim() !== ""}
              <p class="empty">No loaded rows match this filter.</p>
            {/if}
            {#if g.editor && editorPlace && editorProps}
              <!-- A second row for the same cell, so the editor is in a cell for a screen reader too. -->
              <div
                class="editor"
                role="row"
                aria-rowindex={g.editor.row + 2}
                style:left="{editorPlace.left}px"
                style:width="{editorPlace.width}px"
                style:top={editorPlace.upwards ? "auto" : `${editorPlace.edge}px`}
                style:bottom={editorPlace.upwards ? `${editorPlace.edge}px` : "auto"}
              >
                {#key g.editor}
                  <div role="gridcell" aria-colindex={g.editor.col + 1}>
                    {#if g.editor.choices.length > 0}
                      <ChoiceEditor {...editorProps} choices={g.editor.choices} />
                    {:else}
                      <CellEditor {...editorProps} isText={g.editor.isText} />
                    {/if}
                  </div>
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
        row={g.rowNumber(viewRow(g.view, g.focusCell.row))}
        loadFull={value.edited ? undefined : fullOf(g.focusCell)}
        onClose={() => {
          g.closeInspector();
        }}
      />
    {/if}
  {/if}

  {#if g.menu}
    <GridMenu
      x={g.menu.x}
      y={g.menu.y}
      label="Cell"
      items={menuItems}
      onClose={() => g.closeMenu()}
    />
  {/if}

  {#if exportMenu}
    <GridMenu
      {...exportMenu}
      label="Export"
      opener={exportButton}
      items={FORMATS.map(({ format, label }) => ({ label, run: () => void saveAs(format) }))}
      onClose={closeExport}
    />
  {/if}

  {#if caveatText !== ""}
    <p class="refusal" role="alert">{caveatText}</p>
  {/if}
  {#if g.refusal !== null}
    <p class="refusal">{g.refusal}</p>
  {/if}
  {#if demoted.length > 0}
    <p class="refusal" role="status">
      {demoted.join(", ")}
      {demoted.length === 1 ? "is" : "are"} no longer read as numbers or dates, because a later row is
      not.
    </p>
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
  .toolbar {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-1) var(--mirno-space-3);
    border-bottom: 1px solid var(--mirno-rule);
    /* One row of one height. Nothing in it may wrap, or the rows under it would jump. */
    height: 32px;
    box-sizing: border-box;
    flex: none;
    overflow: hidden;
  }
  .gap {
    flex: 1 1 0;
    min-width: 0;
  }
  .toolbar {
    min-width: 0;
  }
  .tool {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex: none;
    min-height: var(--mirno-hit);
    padding: 0 var(--mirno-space-2);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    white-space: nowrap;
  }
  .tool:disabled {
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
    flex: 0 1 180px;
    min-width: 96px;
  }
  .filter-col {
    flex: 0 1 auto;
    min-width: 72px;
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
    flex: 0 1 auto;
    min-width: 48px;
    overflow: hidden;
  }
  .chip-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip :global(svg) {
    flex: none;
  }
  /* The count is what the row is for. The sort chip and the fields give way before it does. */
  .scope {
    flex: 0 0 auto;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .scope.said {
    color: var(--mirno-ink);
    font-weight: 600;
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
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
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
  .hcell.end .hbtn {
    align-items: flex-end;
  }
  .hline {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    line-height: 18px;
  }
  .hname,
  .htype {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Quieter than the name: smaller, lighter and in the code face, as the Explorer writes types. */
  .htype {
    font-family: var(--mirno-font-mono);
    font-size: 11px;
    font-weight: 400;
    line-height: 14px;
    min-height: 14px;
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
