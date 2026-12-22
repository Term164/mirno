<script lang="ts">
  import { ArrowDown, ArrowUp, X } from "@lucide/svelte";
  import type { ResultColumn, TruncationReason } from "@mirno/contracts";
  import { untrack } from "svelte";
  import { alignmentFor, displayCell, formatCount, isIdentifierColumn } from "../format/cell";
  import { ColumnTypeScanner } from "../format/infer";
  import {
    boundsOf,
    buildView,
    clampWidth,
    initialWidths,
    isSelected,
    moveFocus,
    nextSort,
    selectionToTsv,
    viewRow,
    type CellPosition,
    type NavigationKey,
    type Selection,
    type SortState,
  } from "../grid/model";
  import type { RowSource } from "../grid/rows.svelte";
  import {
    columnAtOffset,
    columnStarts,
    columnWindow,
    itemAtOffset,
    rowWindow,
    scrollLeftToReveal,
    scrollTopForIndex,
    scrollTopToReveal,
    virtualTop,
  } from "../grid/window";
  import CellInspector from "./CellInspector.svelte";

  interface Props {
    columns: readonly ResultColumn[];
    source: RowSource;
    /** Accessible name, such as "Weekly signups, version 2". */
    label: string;
    truncated?: TruncationReason | null;
    /** Column ids that are identifiers even though they hold numbers. */
    identifierColumns?: readonly string[];
    rowHeight?: number;
    showToolbar?: boolean;
  }

  let {
    columns,
    source,
    label,
    truncated = null,
    identifierColumns = [],
    rowHeight = 28,
    showToolbar = true,
  }: Props = $props();

  const uid = $props.id();
  const GUTTER = 56;
  const OVERSCAN_ROWS = 6;
  const OVERSCAN_COLS = 2;

  let scroller = $state<HTMLDivElement>();
  let gridElement = $state<HTMLDivElement>();
  let scrollTop = $state(0);
  let scrollLeft = $state(0);
  let clientW = $state(800);
  let clientH = $state(400);
  let widths = $state<number[]>([]);
  let userSized = false;
  let sort = $state<SortState | null>(null);
  let filterInput = $state("");
  let filterApplied = $state("");
  let filterColumn = $state<number | null>(null);
  let selection = $state<Selection | null>(null);
  let inspecting = $state(false);
  let announcement = $state("");

  const hasRows = $derived(source.loadedCount > 0);
  const headerH = $derived(rowHeight + 6);
  const bodyH = $derived(Math.max(0, clientH - headerH));
  const bodyW = $derived(Math.max(0, clientW - GUTTER));

  const view = $derived.by(() => {
    void source.revision;
    void source.rowCount;
    return buildView(
      source,
      sort,
      filterApplied.trim() === "" ? null : { text: filterApplied, col: filterColumn },
    );
  });
  const rows = $derived(
    rowWindow({
      scrollTop,
      viewport: bodyH,
      itemSize: rowHeight,
      count: view.count,
      overscan: OVERSCAN_ROWS,
    }),
  );
  const starts = $derived(columnStarts(widths));
  const cols = $derived(columnWindow(starts, scrollLeft, bodyW, OVERSCAN_COLS));
  const bounds = $derived(selection ? boundsOf(selection) : null);
  const focusCell = $derived(selection?.focus ?? null);
  const activeId = $derived(focusCell ? cellId(focusCell.row, focusCell.col) : undefined);
  const loadedAll = $derived(source.loadedCount >= source.rowCount);
  // Computed columns have no declared type, so what they hold is read from the loaded values.
  const scanner = $derived(new ColumnTypeScanner(columns));
  const effective = $derived.by(() => {
    void source.revision;
    void source.rowCount;
    scanner.update(source);
    return scanner.columns();
  });
  const demoted = $derived.by(() => {
    void effective;
    return scanner.demoted();
  });
  const aligns = $derived(effective.map((c) => alignmentFor(c, identifierColumns)));
  const mono = $derived(
    effective.map(
      (c) =>
        isIdentifierColumn(c, identifierColumns) ||
        c.type === "uuid" ||
        c.type === "json" ||
        c.type === "date" ||
        c.type === "time" ||
        c.type === "timestamp" ||
        c.type === "bytes",
    ),
  );

  function cellId(r: number, c: number): string {
    return `${uid}-r${r}-c${c}`;
  }

  /* ---------- sizing ---------- */

  $effect(() => {
    if (!scroller) return;
    const element = scroller;
    const measure = () => {
      clientW = element.clientWidth;
      clientH = element.clientHeight;
    };
    measure();
    const watcher = new ResizeObserver(measure);
    watcher.observe(element);
    return () => watcher.disconnect();
  });

  $effect(() => {
    const current = columns;
    void hasRows;
    if (userSized && widths.length === current.length) return;
    untrack(() => {
      widths = initialWidths(current, source);
      userSized = false;
    });
  });

  $effect(() => {
    // Reset view state when the columns change, since positions no longer mean the same thing.
    void columns;
    untrack(() => {
      sort = null;
      selection = null;
      inspecting = false;
      filterInput = "";
      filterApplied = "";
      filterColumn = null;
      userSized = false;
    });
  });

  $effect(() => {
    source.ensure?.(rows.first, rows.end);
  });

  let filterTimer: ReturnType<typeof setTimeout> | undefined;
  function onFilterInput(): void {
    clearTimeout(filterTimer);
    filterTimer = setTimeout(() => {
      filterApplied = filterInput;
      announcement =
        filterInput.trim() === ""
          ? "Filter cleared."
          : `Filter matched ${formatCount(view.count)} of ${formatCount(source.loadedCount)} loaded rows.`;
    }, 150);
  }

  $effect(() => {
    // Keep the match count current after the filter is applied.
    if (filterApplied.trim() !== "") {
      announcement = `Filter matched ${formatCount(view.count)} of ${formatCount(source.loadedCount)} loaded rows.`;
    }
  });

  $effect(() => () => clearTimeout(filterTimer));

  /* ---------- scrolling ---------- */

  function onScroll(event: Event): void {
    const el = event.currentTarget as HTMLDivElement;
    scrollTop = el.scrollTop;
    scrollLeft = el.scrollLeft;
  }

  function reveal(position: CellPosition): void {
    if (!scroller) return;
    const top = scrollTopToReveal(position.row, {
      scrollTop,
      viewport: bodyH,
      itemSize: rowHeight,
      count: view.count,
    });
    const left = scrollLeftToReveal(position.col, starts, scrollLeft, bodyW);
    if (top !== null) scroller.scrollTop = top;
    if (left !== null) scroller.scrollLeft = left;
    if (top !== null) scrollTop = scroller.scrollTop;
    if (left !== null) scrollLeft = scroller.scrollLeft;
  }

  /* ---------- selection ---------- */

  function select(anchor: CellPosition, focus: CellPosition): void {
    selection = { anchor, focus };
  }

  function lastCol(): number {
    return Math.max(0, columns.length - 1);
  }

  function pageRows(): number {
    return Math.max(1, Math.floor(bodyH / rowHeight) - 1);
  }

  function describeCell(position: CellPosition): string {
    const column = columns[position.col];
    const cell = source.rowAt(viewRow(view, position.row))?.[position.col];
    const shown = cell ? displayCell(cell).text : "not loaded";
    return `Row ${position.row + 1} of ${formatCount(view.count)}, ${column?.name ?? "column"}: ${shown}`;
  }

  function applySort(col: number, direction?: "asc" | "desc"): void {
    sort = direction ? { col, direction } : nextSort(sort, col);
    selection = null;
    if (scroller) scroller.scrollTop = 0;
    const name = columns[col]?.name ?? "column";
    announcement = sort
      ? `Sorted loaded rows by ${name}, ${sort.direction === "asc" ? "ascending" : "descending"}. This does not change the query.`
      : "Sort cleared.";
  }

  function resizeColumn(col: number, width: number): void {
    const next = [...widths];
    next[col] = clampWidth(width);
    widths = next;
    userSized = true;
  }

  function copySelection(
    withHeaders: boolean,
    spreadsheet = false,
  ): { text: string; message: string } | null {
    if (!bounds) return null;
    const result = selectionToTsv(bounds, columns, source, view, {
      headers: withHeaders,
      spreadsheet,
    });
    const rowsText = `${result.rows} ${result.rows === 1 ? "row" : "rows"}`;
    const colsText = `${result.cols} ${result.cols === 1 ? "column" : "columns"}`;
    return {
      text: result.text,
      message: `Copied ${rowsText}, ${colsText}${withHeaders ? " with headers" : ""}${spreadsheet ? " for a spreadsheet" : ""}.${result.incomplete ? " Some values were previews or placeholders, not the full stored value." : ""}${result.formulaRisk && !spreadsheet ? " Some text starts with = + - or @ and a spreadsheet may run it as a formula. Use Copy for spreadsheets." : ""}`,
    };
  }

  async function writeClipboard(copied: { text: string; message: string } | null): Promise<void> {
    if (!copied) {
      announcement = "Select cells first.";
      return;
    }
    try {
      await navigator.clipboard.writeText(copied.text);
      announcement = copied.message;
    } catch {
      announcement = "The browser did not allow copying.";
    }
  }

  function onCopy(event: ClipboardEvent): void {
    if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement)
      return;
    const copied = copySelection(false);
    if (!copied || !event.clipboardData) return;
    event.clipboardData.setData("text/plain", copied.text);
    event.preventDefault();
    announcement = copied.message;
  }

  function onKeyDown(event: KeyboardEvent): void {
    if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement)
      return;
    if (event.target instanceof HTMLButtonElement && event.target.closest(".inspector")) return;
    const mod = event.ctrlKey || event.metaKey;
    if (view.count === 0) return;
    const current = selection?.focus ?? { row: 0, col: 0 };

    if (event.altKey && !mod) {
      if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        applySort(current.col, event.key === "ArrowUp" ? "asc" : "desc");
        return;
      }
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        event.preventDefault();
        const step = (event.shiftKey ? 64 : 16) * (event.key === "ArrowLeft" ? -1 : 1);
        resizeColumn(current.col, (widths[current.col] ?? 120) + step);
        const column = columns[current.col];
        announcement = `${column?.name ?? "Column"} is ${widths[current.col]} pixels wide.`;
        return;
      }
      if (event.key === "Backspace") {
        event.preventDefault();
        sort = null;
        announcement = "Sort cleared.";
        return;
      }
    }

    if (mod && event.key.toLowerCase() === "a") {
      event.preventDefault();
      select({ row: 0, col: 0 }, { row: view.count - 1, col: lastCol() });
      announcement = `Selected all ${formatCount(view.count)} rows.`;
      return;
    }
    if (mod && event.shiftKey && event.key.toLowerCase() === "c") {
      event.preventDefault();
      void writeClipboard(copySelection(true));
      return;
    }
    if (mod && event.altKey && event.code === "KeyC") {
      event.preventDefault();
      void writeClipboard(copySelection(true, true));
      return;
    }
    if (event.key === " " && (event.shiftKey || mod)) {
      event.preventDefault();
      if (event.shiftKey)
        select({ row: current.row, col: 0 }, { row: current.row, col: lastCol() });
      else select({ row: 0, col: current.col }, { row: view.count - 1, col: current.col });
      return;
    }
    if (event.key === "Enter" || event.key === "F2") {
      event.preventDefault();
      if (!selection) select(current, current);
      inspecting = !inspecting;
      return;
    }
    if (event.key === "Escape" && inspecting) {
      event.preventDefault();
      event.stopPropagation();
      inspecting = false;
      return;
    }

    const keys: readonly string[] = [
      "ArrowUp",
      "ArrowDown",
      "ArrowLeft",
      "ArrowRight",
      "Home",
      "End",
      "PageUp",
      "PageDown",
    ];
    if (!keys.includes(event.key) || event.altKey) return;
    event.preventDefault();
    const target = moveFocus(current, event.key as NavigationKey, {
      rows: view.count,
      cols: columns.length,
      pageRows: pageRows(),
      jump: mod,
    });
    if (event.shiftKey && selection) select(selection.anchor, target);
    else select(target, target);
    // Jumps land the row at the top so the destination is easy to find.
    if ((event.key === "Home" || event.key === "End") && mod && scroller) {
      scroller.scrollTop = scrollTopForIndex(target.row, {
        viewport: bodyH,
        itemSize: rowHeight,
        count: view.count,
      });
      scrollTop = scroller.scrollTop;
    }
    reveal(target);
  }

  function onFocusGrid(event: FocusEvent): void {
    if (event.target !== gridElement) return;
    if (!selection && view.count > 0) select({ row: 0, col: 0 }, { row: 0, col: 0 });
  }

  function hitTest(clientX: number, clientY: number): CellPosition | null {
    if (!scroller || view.count === 0) return null;
    const rect = scroller.getBoundingClientRect();
    const x = clientX - rect.left - GUTTER + scrollLeft;
    const y = clientY - rect.top - headerH;
    const row = itemAtOffset(Math.max(0, Math.min(y, bodyH - 1)), {
      scrollTop,
      viewport: bodyH,
      itemSize: rowHeight,
      count: view.count,
    });
    const col = columnAtOffset(starts, Math.max(0, Math.min(x, (starts[columns.length] ?? 1) - 1)));
    if (row === null || col === null) return null;
    return { row, col };
  }

  function onPointerDownCell(event: PointerEvent, row: number, col: number): void {
    if (event.button !== 0) return;
    gridElement?.focus({ preventScroll: true });
    const target = { row, col };
    if (event.shiftKey && selection) select(selection.anchor, target);
    else select(target, target);
    const move = (e: PointerEvent) => {
      const hit = hitTest(e.clientX, e.clientY);
      if (hit && selection) {
        select(selection.anchor, hit);
        reveal(hit);
      }
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  function onPointerDownRowHeader(event: PointerEvent, row: number): void {
    if (event.button !== 0) return;
    gridElement?.focus({ preventScroll: true });
    const full = { row, col: lastCol() };
    if (event.shiftKey && selection) select(selection.anchor, full);
    else select({ row, col: 0 }, full);
  }

  /** One listener on the body finds the cell or row header under the pointer. */
  function onBodyPointerDown(event: PointerEvent): void {
    if (!(event.target instanceof Element)) return;
    const cell = event.target.closest<HTMLElement>("[data-cell]");
    if (cell) {
      onPointerDownCell(event, Number(cell.dataset["r"]), Number(cell.dataset["c"]));
      return;
    }
    const header = event.target.closest<HTMLElement>("[data-rowhead]");
    if (header) onPointerDownRowHeader(event, Number(header.dataset["r"]));
  }

  function startResize(event: PointerEvent, col: number): void {
    event.preventDefault();
    event.stopPropagation();
    const handle = event.currentTarget as HTMLElement;
    handle.setPointerCapture(event.pointerId);
    const startX = event.clientX;
    const startWidth = widths[col] ?? 120;
    const move = (e: PointerEvent) => resizeColumn(col, startWidth + e.clientX - startX);
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  }

  function fitColumn(col: number): void {
    const column = columns[col];
    if (!column) return;
    const fitted = initialWidths([column], source, 200)[0];
    if (fitted !== undefined) resizeColumn(col, fitted);
  }

  function clearFilter(): void {
    filterInput = "";
    filterApplied = "";
    announcement = "Filter cleared.";
  }

  const scope = $derived.by(() => {
    const total = formatCount(source.rowCount);
    const loaded = formatCount(source.loadedCount);
    if (truncated) {
      return `Covers the ${loaded} rows the query returned before it stopped. The full query has more rows. Change the query to reach them.`;
    }
    if (!loadedAll)
      return `Covers ${loaded} of ${total} rows loaded so far. The full query is unchanged.`;
    if (source.loadedCount === 1)
      return "Covers the only row of this result. The query itself is unchanged.";
    return `Covers all ${total} rows of this result. The query itself is unchanged.`;
  });

  const sortLabel = $derived(
    sort
      ? `Sorted by ${columns[sort.col]?.name ?? "column"}, ${sort.direction === "asc" ? "ascending" : "descending"}`
      : "",
  );
  const truncationText = $derived(
    truncated === "byteLimit"
      ? "Truncated. The query stopped at the size limit, so more rows exist."
      : "Truncated. The query stopped at the row limit, so more rows exist.",
  );
</script>

<div class="wrap mirno-view">
  {#if showToolbar}
    <div class="toolbar" role="group" aria-label="Loaded rows: sort and filter">
      <span class="scope-label">Loaded rows</span>
      <input
        class="filter"
        type="search"
        placeholder="Filter loaded rows"
        aria-label="Filter loaded rows"
        bind:value={filterInput}
        oninput={onFilterInput}
        onkeydown={(e) => {
          if (e.key === "Escape" && filterInput !== "") {
            e.stopPropagation();
            clearFilter();
          }
        }}
      />
      <select
        class="filter-col"
        aria-label="Filter column"
        bind:value={filterColumn}
        onchange={onFilterInput}
      >
        <option value={null}>All columns</option>
        {#each columns as column, i (column.id)}
          <option value={i}>{column.name}</option>
        {/each}
      </select>
      {#if sort}
        <button
          type="button"
          class="chip"
          onclick={() => ((sort = null), (announcement = "Sort cleared."))}
        >
          {sortLabel}
          <X size={14} aria-hidden="true" />
          <span class="mirno-sr-only">Clear sort</span>
        </button>
      {/if}
      <button
        type="button"
        class="copy-sheet"
        disabled={!bounds}
        title="Copies the selection with headers. Text that starts with = + - or @ gets an apostrophe so a spreadsheet cannot run it as a formula."
        onclick={() => void writeClipboard(copySelection(true, true))}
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
  {/if}

  <div
    bind:this={gridElement}
    class="grid"
    role="grid"
    tabindex="0"
    aria-label={label}
    aria-rowcount={view.count + 1}
    aria-colcount={columns.length}
    aria-multiselectable="true"
    aria-activedescendant={activeId}
    aria-describedby="{uid}-help"
    aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown Alt+ArrowLeft Alt+ArrowRight Control+C Control+Alt+C"
    onkeydown={onKeyDown}
    oncopy={onCopy}
    onfocus={onFocusGrid}
  >
    <p id="{uid}-help" class="mirno-sr-only">
      {formatCount(view.count)} rows and {columns.length} columns. Arrow keys move between cells. Shift
      extends the selection. Control or Command with C copies exact tab separated values. Adding Alt copies
      for a spreadsheet. Alt with up or down arrow sorts the loaded rows by the current column. Alt with
      left or right arrow resizes the column. Enter inspects the value.
    </p>
    <div class="scroller" bind:this={scroller} onscroll={onScroll}>
      <div
        class="spacer"
        style:height="{rows.scrollHeight + headerH}px"
        style:width="{(starts[columns.length] ?? 0) + GUTTER}px"
      >
        <div class="layer" style:width="{clientW}px" style:height="{clientH}px">
          <div class="header" role="row" aria-rowindex={1} style:height="{headerH}px">
            <div class="gutter head-gutter" role="columnheader" style:width="{GUTTER}px">
              <span class="mirno-sr-only">Row number</span>
            </div>
            <div class="header-cells" role="presentation" style:left="{GUTTER}px">
              {#each { length: cols.end - cols.first } as _, k (k)}
                {const c = $derived(cols.first + k)}
                {const column = $derived(columns[c])}
                {#if column}
                  <div
                    class={["hcell", aligns[c] === "end" && "end"]}
                    role="columnheader"
                    aria-colindex={c + 1}
                    aria-sort={sort?.col === c
                      ? sort.direction === "asc"
                        ? "ascending"
                        : "descending"
                      : "none"}
                    style:left="{(starts[c] ?? 0) - scrollLeft}px"
                    style:width="{widths[c] ?? 120}px"
                  >
                    <button
                      type="button"
                      class="hbtn"
                      tabindex="-1"
                      title="{column.name} · {column.databaseType}. Sort loaded rows."
                      onclick={() => applySort(c)}
                    >
                      <span class="hname">{column.name}</span>
                      {#if sort?.col === c}
                        {#if sort.direction === "asc"}<ArrowUp
                            size={14}
                            aria-hidden="true"
                          />{:else}<ArrowDown size={14} aria-hidden="true" />{/if}
                      {/if}
                    </button>
                    <div
                      class="resize"
                      role="separator"
                      aria-orientation="vertical"
                      aria-label="Resize {column.name}"
                      aria-valuenow={widths[c] ?? 120}
                      aria-valuemin={64}
                      aria-valuemax={640}
                      onpointerdown={(e) => startResize(e, c)}
                      ondblclick={() => fitColumn(c)}
                    ></div>
                  </div>
                {/if}
              {/each}
            </div>
          </div>

          <div
            class="body"
            role="presentation"
            onpointerdown={onBodyPointerDown}
            style:top="{headerH}px"
            style:height="{bodyH}px"
          >
            {#each { length: rows.end - rows.first } as _, i (rows.first + i)}
              {const r = $derived(rows.first + i)}
              {const data = $derived(source.rowAt(viewRow(view, r)))}
              <div
                class="row"
                role="row"
                aria-rowindex={r + 2}
                style:top="{rows.offset + i * rowHeight}px"
                style:height="{rowHeight}px"
              >
                <div
                  class="gutter row-gutter"
                  role="rowheader"
                  style:width="{GUTTER}px"
                  data-rowhead=""
                  data-r={r}
                >
                  {formatCount(viewRow(view, r) + 1)}
                </div>
                <div class="cells" role="presentation" style:left="{GUTTER}px">
                  {#each { length: cols.end - cols.first } as _, k (k)}
                    {const c = $derived(cols.first + k)}
                    {#if columns[c]}
                      {const cell = $derived(data?.[c])}
                      {const shown = $derived(cell ? displayCell(cell) : null)}
                      <div
                        id={cellId(r, c)}
                        class={[
                          "cell",
                          shown?.kind ?? "loading",
                          aligns[c] === "end" && "end",
                          mono[c] && shown?.kind !== "null" && shown?.kind !== "empty" && "mono",
                          isSelected(bounds, r, c) && "selected",
                          focusCell?.row === r && focusCell?.col === c && "active",
                        ]}
                        role="gridcell"
                        aria-colindex={c + 1}
                        aria-selected={isSelected(bounds, r, c)}
                        title={shown?.description ?? undefined}
                        style:left="{(starts[c] ?? 0) - scrollLeft}px"
                        style:width="{widths[c] ?? 120}px"
                        data-cell=""
                        data-r={r}
                        data-c={c}
                      >
                        {#if shown}
                          <span class="text">{shown.text}</span>
                          {#if shown.truncated}
                            <span class="trunc" aria-hidden="true">…</span>
                            <span class="mirno-sr-only">(truncated)</span>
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
            {#if view.count === 0 && filterApplied.trim() !== ""}
              <p class="empty">No loaded rows match this filter.</p>
            {/if}
          </div>
        </div>
      </div>
    </div>
  </div>

  {#if inspecting && focusCell}
    {const col = $derived(columns[focusCell.col])}
    {const cell = $derived(source.rowAt(viewRow(view, focusCell.row))?.[focusCell.col])}
    {#if col}
      <CellInspector
        column={col}
        {cell}
        row={viewRow(view, focusCell.row) + 1}
        onClose={() => {
          inspecting = false;
          gridElement?.focus({ preventScroll: true });
        }}
      />
    {/if}
  {/if}

  {#if truncated}
    <p class="truncation" role="status"><strong>{truncationText}</strong></p>
  {/if}
  <p class="mirno-sr-only" role="status" aria-live="polite">{announcement}</p>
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
  .grid:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: -2px;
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
    overflow: hidden;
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
