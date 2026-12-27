<script lang="ts">
  import { Copy, Download, Search, X } from "@lucide/svelte";
  import { toServiceError, type ExportFormat, type SavedFile } from "@mirno/contracts";
  import { inert } from "../format/inert";
  import { COPY_INCOMPLETE, savedCaveat, savedNotice, sortLabel } from "../grid/announce";
  import type { GridController } from "../grid/controller.svelte";
  import type { RowSource } from "../grid/rows.svelte";
  import { isComposing } from "../keys";
  import GridMenu from "./GridMenu.svelte";

  interface Props {
    g: GridController;
    /** The query stopped before its last row. */
    truncated: boolean;
    /** Saves every row as a file. Null when the person changed their mind. */
    save: ((format: ExportFormat) => Promise<SavedFile | null>) | undefined;
    unfinished: boolean;
    /** What went wrong or is missing after a copy or an export of `source`, or nothing. */
    onCaveat: (source: RowSource, text: string) => void;
  }

  let { g, truncated, save, unfinished, onCaveat }: Props = $props();

  const FORMATS: { format: ExportFormat; label: string }[] = [
    { format: "csv", label: "Save as CSV…" },
    { format: "spreadsheetCsv", label: "Save as CSV for spreadsheets…" },
    { format: "json", label: "Save as JSON…" },
  ];

  const arranged = $derived(g.arranged);
  const words = $derived(arranged.words);
  const sorted = $derived(
    arranged.sort ? sortLabel(arranged.sort, g.columns[arranged.sort.col]?.name ?? "column") : "",
  );
  const scope = $derived(arranged.scope(g.source, truncated, g.view.count));
  const loading = $derived(g.source.loadedCount < g.source.rowCount);

  let exportButton = $state<HTMLButtonElement>();
  let exportMenu = $state.raw<{ x: number; y: number } | null>(null);
  let saving = $state(false);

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
    const copied = g.clipboard.table();
    onCaveat(g.source, copied?.incomplete ? COPY_INCOMPLETE : "");
    await g.clipboard.write(copied);
  }

  async function saveAs(format: ExportFormat): Promise<void> {
    if (!save || saving) return;
    const { source } = g;
    const rest = words.rest(truncated);
    saving = true;
    onCaveat(source, "");
    try {
      const file = await save(format);
      if (!file) return;
      const caveat = savedCaveat(file, rest);
      const notice = savedNotice(file);
      onCaveat(source, caveat);
      g.announcer.tell(`${notice}. ${caveat}`.trim(), notice);
    } catch (error) {
      onCaveat(source, toServiceError(error).message);
    } finally {
      saving = false;
    }
  }

  function onFilterKey(event: KeyboardEvent): void {
    if (event.key === "Enter" && !isComposing(event)) arranged.search();
    if (event.key === "Escape" && arranged.filterInput !== "") {
      event.stopPropagation();
      arranged.clearFilter();
    }
  }
</script>

<div class="toolbar" role="group" aria-label="{words.rows}: sort and filter">
  <input
    class="m-input small filter"
    type="search"
    placeholder={words.filter}
    aria-label={words.filter}
    bind:value={arranged.filterInput}
    oninput={() => arranged.typed()}
    onkeydown={onFilterKey}
  />
  <select
    class="m-input small filter-col"
    aria-label="Filter column"
    bind:value={arranged.filterColumn}
    onchange={() => arranged.search()}
  >
    <option value={null}>All columns</option>
    {#each g.columns as column, i (column.id)}
      {#if arranged.canFilter(column)}
        <option value={i}>{inert(column.name)}</option>
      {/if}
    {/each}
  </select>
  {#if arranged.waits}
    <button
      type="button"
      class="m-btn small"
      aria-label="Search"
      title="Search the table"
      onclick={() => arranged.search()}
    >
      <Search size={14} aria-hidden="true" />
    </button>
  {/if}
  {#if sorted !== ""}
    <button
      type="button"
      class="m-btn small chip"
      title="{sorted}. Clear sort."
      onclick={() => arranged.clearSort()}
    >
      <span class="chip-text">{sorted}</span>
      <X size={14} aria-hidden="true" />
      <span class="mirno-sr-only">Clear sort</span>
    </button>
  {/if}
  <span class="gap"></span>
  <!-- Read out by the live region of the grid, so it is not announced twice. -->
  <span
    class={["scope", g.announcer.shown !== "" && "said"]}
    title={g.announcer.shown === "" ? scope.full : undefined}
  >
    {g.announcer.shown === "" ? scope.label : g.announcer.shown}
  </span>
  <button
    type="button"
    class="m-btn small"
    disabled={g.view.count === 0 || loading}
    title="Copies all rows shown here with headers, to paste into a spreadsheet. Text that starts with = + - or @ gets an apostrophe so it cannot run as a formula."
    onclick={() => void copyTable()}
  >
    <Copy size={14} aria-hidden="true" />
    {words.copy}
  </button>
  {#if save}
    <button
      bind:this={exportButton}
      type="button"
      class="m-btn small"
      aria-haspopup="menu"
      aria-expanded={exportMenu !== null}
      disabled={unfinished || saving}
      title={words.exports}
      onclick={toggleExport}
    >
      <Download size={14} aria-hidden="true" /> Export
    </button>
  {/if}
</div>

{#if exportMenu}
  <GridMenu
    {...exportMenu}
    label="Export"
    opener={exportButton}
    items={FORMATS.map(({ format, label }) => ({ label, run: () => void saveAs(format) }))}
    onClose={closeExport}
  />
{/if}

<style>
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
    min-width: 0;
    overflow: hidden;
  }
  .gap {
    flex: 1 1 0;
    min-width: 0;
  }
  .m-btn {
    flex: none;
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
    flex: 0 1 auto;
    min-width: 48px;
    overflow: hidden;
    background: var(--mirno-selected);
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
</style>
