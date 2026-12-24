<script lang="ts">
  import { firstRows } from "../lib/first-rows";
  import { showsGrid } from "../lib/grid-visibility";
  import type { Cell, ChartSpec } from "@mirno/contracts";
  import { defaults } from "@mirno/contracts";
  import { ResultChart, ResultGrid, StateNotice } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { noticeButtonsFor } from "../lib/result-actions";
  import { canDescribeChange, fixableProblem } from "../lib/ask-about";
  import { resultNotices, type NoticeSpec } from "../lib/rules/result-state";
  import { changeSince } from "../lib/rules/stale";
  import { lookAgain, tableOfStatement } from "../lib/preview-tab";
  import { sameStatement } from "../lib/sql";
  import { isPart, pagerOf, sortable, type TableLook } from "../lib/table-look";
  import { useCommands } from "../lib/commands/commands.svelte";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { newRowColumns } from "../lib/state/new-row.svelte";
  import { canBeAsked } from "../lib/rules/provider";
  import { suggestChart } from "../lib/suggest";
  import AddRow from "./AddRow.svelte";
  import AgentAnswer from "./AgentAnswer.svelte";
  import ChangeAsk from "./ChangeAsk.svelte";
  import ChartAsk from "./ChartAsk.svelte";
  import ChartBuilder from "./ChartBuilder.svelte";
  import EditBar from "./EditBar.svelte";
  import TablePager from "./TablePager.svelte";
  import QueryAsk from "./QueryAsk.svelte";
  import OtherEdits from "./OtherEdits.svelte";
  import ResultHead from "./ResultHead.svelte";
  import ExplainView from "./ExplainView.svelte";
  import { prefs } from "../lib/prefs.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const app = useApp();
  const commands = useCommands();
  const ui = useUi();

  const connection = $derived(app.connection(tab.connectionId));
  const version = $derived(tab.shown);
  const result = $derived(tab.shownResult);
  const rowHeight = $derived(
    prefs.density === "comfortable"
      ? defaults.grid.comfortableRowHeightPx
      : defaults.grid.rowHeightPx,
  );

  /** Rows loaded so far, as plain arrays for the chart. Re-read whenever pages arrive. */
  const chartRows = $derived<Cell[][]>(
    result ? firstRows(result.rows, defaults.charts.maxRows) : [],
  );

  const chartSpec = $derived<ChartSpec | null>(version?.chart ?? null);

  /** Whether an agent can prepare a chart. Without one the person sets it up. */
  const agent = $derived(canBeAsked(app.providers.selected));

  /** Without rows to show, the agent can write the query, or correct the one that failed. */
  const asksQuery = $derived(
    agent &&
      connection !== null &&
      tab.view === "table" &&
      !tab.busy &&
      tab.withoutResult &&
      (tab.runError === null && result === null ? version === null : fixableProblem(tab) !== null),
  );
  const describing = $derived(tab.describingChange && canDescribeChange(tab, connection, agent));
  const rowColumns = $derived(tab.newRow.open ? newRowColumns(tab, connection) : null);
  /** The agent's question field says what to do in an empty tab. */
  const untouched = $derived(asksQuery && version === null && !tab.runError && !tab.isCopy);

  const actionContext = $derived({ app, ui, tab, connection });

  // Computed columns have no declared type, so the suggestion reads what the loaded values are.
  const effectiveColumns = $derived.by(() => {
    if (!result) return [];
    void result.rows.revision;
    void result.rows.rowCount;
    return result.rows.types.read(result.columns, result.rows);
  });

  /** Rows that are still coming in, or stopped half way, are only read. */
  const editing = $derived(
    result?.status === "ready"
      ? {
          rules: result.cells.rules,
          edits: result.cells.edits,
          onDelete: (rows: readonly number[]) => void app.proposals.proposeDeletion(result, rows),
        }
      : undefined,
  );
  $effect(() => {
    if (tab.view === "table" && result?.status === "ready") void result.cells.check(app.client);
  });

  const truncation = $derived(result?.summary?.truncated ?? null);

  /** The rows are some of a table, so sorting, filtering and paging ask the database again. */
  const part = $derived.by(() => {
    const summary = result?.summary;
    if (!version || !summary || tab.removed) return null;
    if (!tab.replacing && !sameStatement(version.sql, tab.sql)) return null;
    const shown = tableOfStatement(app, tab, version);
    const size = { rows: summary.rows, truncated: summary.truncated !== null };
    if (!shown || !isPart(shown.look, size)) return null;
    return { shown, pager: pagerOf(shown, size) };
  });
  const whole = $derived.by(() => {
    if (!part) return undefined;
    const { table, look } = part.shown;
    const again = (next: Partial<TableLook>): void =>
      void lookAgain(app, tab, table, { ...look, offset: 0, ...next });
    return {
      sort: look.order,
      filter: look.filter,
      columns: sortable(table),
      offset: look.offset,
      onSort: (order: TableLook["order"]) => again({ order }),
      onFilter: (filter: TableLook["filter"]) => again({ filter }),
    };
  });

  const changedSince = $derived(
    connection
      ? changeSince(app.proposals.receipts, connection.id, result?.summary?.executedAt ?? null)
      : null,
  );
  // A table that was opened from the explorer shows its rows as they are after a change. Rows that
  // SQL of a person gave, or that are being edited, stay as they were read, and a notice says so.
  $effect(() => {
    if (!changedSince || !version || tab.busy || connection?.status.kind !== "connected") return;
    if (result?.status !== "ready" || result.cells.edits.count > 0) return;
    if (tab.readAgainAfter === changedSince.at || !sameStatement(version.sql, tab.sql)) return;
    const shown = tableOfStatement(app, tab, version);
    if (!shown) return;
    // Once for each change, also when the clock of the server is ahead.
    tab.readAgainAfter = changedSince.at;
    void lookAgain(app, tab, shown.table, shown.look);
  });

  const runName = $derived(connection ? `Run on ${connection.name}` : "Run");

  const notices = $derived(
    resultNotices({
      view: tab.view,
      runError: tab.runError,
      canPropose: tab.writeAtCaret !== null,
      changedSince,
      connection: connection ? { name: connection.name, status: connection.status.kind } : null,
      isCopy: tab.isCopy,
      version: version?.version ?? null,
      result: result
        ? {
            status: result.status,
            loadedCount: result.rows.loadedCount,
            rowCount: result.rows.rowCount,
            executedAt: result.summary?.executedAt ?? null,
            cancelConfirmed: result.cancelConfirmed,
            error: result.error,
          }
        : null,
      runName,
      runShortcut: commands.get("runStatement").shortcutLabel,
      cancelShortcut: commands.get("cancelQuery").shortcutLabel,
    }),
  );
</script>

{#snippet placed(spec: NoticeSpec)}
  <StateNotice
    tone={spec.tone}
    title={spec.title}
    body={spec.body}
    live={spec.live}
    compact={spec.compact}
    actions={noticeButtonsFor(actionContext, spec)}
  />
{/snippet}

{#snippet builder()}
  {#if version && result}
    <ChartBuilder
      columns={result.columns}
      initial={chartSpec ?? suggestChart(effectiveColumns, result.rows.rowCount)}
      onApply={(spec) => void app.runner.setChart(tab, version.version, spec)}
    />
  {/if}
{/snippet}

<div class="pane">
  <ResultHead {tab} />
  <OtherEdits {tab} />

  <div
    id="view-panel-{tab.id}"
    class="body"
    role="tabpanel"
    aria-labelledby="view-{tab.id}-{tab.view}"
  >
    {#if tab.view === "explain"}
      <ExplainView {tab} />
    {:else}
      {#each notices.filter((n) => n.slot === "notice") as notice (notice.spec.title)}
        <div class="notice">{@render placed(notice.spec)}</div>
      {/each}
      {#each notices.filter((n) => n.slot === "empty" && !untouched) as notice (notice.spec.title)}
        <div class="empty">{@render placed(notice.spec)}</div>
      {/each}
      {#if asksQuery}<QueryAsk {tab} />{/if}

      {#if !version || !result || notices.some((n) => n.slot === "empty")}
        <!-- The notices above say it. -->
      {:else if result.status === "loading" && result.rows.loadedCount === 0}
        <p class="empty" role="status">Loading rows.</p>
      {:else if tab.view === "table"}
        {#if describing}
          <ChangeAsk {tab} />
        {/if}
        {#if rowColumns}
          <AddRow {tab} columns={rowColumns} />
        {/if}
        {#if showsGrid(result)}
          <div class={["grid", (describing || rowColumns) && "below"]}>
            <ResultGrid
              columns={result.columns}
              source={result.rows}
              label="{tab.title}, version {version.version}"
              truncated={truncation}
              {rowHeight}
              {editing}
              loadFull={(row, column) => app.runner.fullValue(result, row, column)}
              save={(format) => app.runner.saveResult(result, format)}
              unfinished={result.status !== "ready"}
              {whole}
            />
          </div>
          <EditBar {result} />
          {#if part}
            <TablePager
              shown={part.shown}
              pager={part.pager}
              busy={tab.busy}
              onLook={(look) => void lookAgain(app, tab, part.shown.table, look)}
            />
          {/if}
        {/if}
      {:else}
        <div class="chart">
          <AgentAnswer
            ask={tab.asks.chart}
            label="Chart from the agent"
            doing="is preparing a chart"
            elsewhere="prepared no chart. The conversation says why."
          />
          {#if chartSpec}
            <ResultChart
              chart={chartSpec}
              columns={result.columns}
              rows={chartRows}
              totalRows={result.rows.rowCount}
              truncated={truncation !== null}
            />
          {/if}
          {#if agent}
            <ChartAsk {tab} columns={effectiveColumns} rows={chartRows} />
          {:else if !chartSpec}
            <StateNotice
              tone="neutral"
              title="No chart for this version"
              body="Pick the columns to draw. The table stays as it is."
            />
          {/if}
          {#if agent || chartSpec}
            <details class="rebuild">
              <summary>Set it up yourself</summary>
              {@render builder()}
            </details>
          {:else}
            {@render builder()}
          {/if}
        </div>
      {/if}
    {/if}
  </div>
</div>

<style>
  .pane {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: auto;
  }
  .notice,
  .empty {
    padding: 8px 20px;
    flex: none;
  }
  .grid {
    display: grid;
    flex: 1;
    min-height: 0;
    margin: 0 8px;
    border-top: 1px solid var(--mirno-rule);
  }
  /* Some rows stay in view below the change that is described. The pane scrolls if they do not fit. */
  .grid.below {
    min-height: calc(var(--mirno-row-height) * 7);
  }
  .chart {
    padding: 8px 20px 16px;
    display: grid;
    gap: 12px;
    align-content: start;
  }
  .rebuild summary {
    cursor: pointer;
    min-height: var(--mirno-hit);
    color: var(--mirno-accent);
    font-weight: 600;
  }
</style>
