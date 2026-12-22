<script lang="ts">
  import { showsGrid } from "../lib/grid-visibility";
  import type { Cell, ChartSpec, NextAction } from "@mirno/contracts";
  import { defaults } from "@mirno/contracts";
  import {
    ResultChart,
    ResultGrid,
    StateNotice,
    formatCount,
    formatUtc,
    type NoticeAction,
  } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { noticeActionsFor } from "../lib/result-actions";
  import { useCommands } from "../lib/commands/commands.svelte";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { suggestChart } from "../lib/suggest";
  import ChartBuilder from "./ChartBuilder.svelte";
  import ResultHead from "./ResultHead.svelte";
  import ResultProvenance from "./ResultProvenance.svelte";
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
  const version = $derived(tab.active);
  const result = $derived(tab.activeResult);
  const connected = $derived(connection?.status.kind === "connected");
  const stale = $derived(result !== null && result.status === "ready" && !connected);
  const rowHeight = $derived(
    prefs.density === "comfortable"
      ? defaults.grid.comfortableRowHeightPx
      : defaults.grid.rowHeightPx,
  );

  /** Rows loaded so far, as plain arrays for the chart. Re-read whenever pages arrive. */
  const chartRows = $derived.by((): Cell[][] => {
    if (!result) return [];
    void result.rows.revision;
    const rows: Cell[][] = [];
    const limit = Math.min(result.rows.rowCount, defaults.charts.maxRows);
    for (let i = 0; i < limit; i += 1) {
      const row = result.rows.rowAt(i);
      if (row) rows.push([...row]);
    }
    return rows;
  });

  const chartSpec = $derived<ChartSpec | null>(version?.chart ?? null);

  const actionsFor = (action: NextAction | undefined): NoticeAction[] =>
    noticeActionsFor({ app, ui, tab, connection }, action);

  function runAgain(versionNumber: number, why: string): NoticeAction[] {
    return [
      connected
        ? { label: "Run again", onclick: () => void app.runner.runVersionAgain(tab, versionNumber) }
        : { label: "Run again", onclick: () => undefined, disabled: true, reason: why },
    ];
  }

  // Computed columns have no declared type, so the suggestion reads what the loaded values are.
  const effectiveColumns = $derived.by(() => {
    if (!result) return [];
    void result.rows.revision;
    void result.rows.rowCount;
    return result.rows.types.read(result.columns, result.rows);
  });

  const truncation = $derived(result?.summary?.truncated ?? null);

  const targetName = $derived(connection?.name ?? "Unknown connection");
  const runName = $derived(connection ? `Run on ${connection.name}` : "Run");
</script>

<div class="pane">
  <ResultHead {tab} />

  <div
    id="view-panel-{tab.id}"
    class="body"
    role="tabpanel"
    aria-labelledby="view-{tab.id}-{tab.view}"
  >
    {#if tab.view === "explain"}
      <ExplainView {tab} />
    {:else}
      {#if tab.runError}
        <div class="notice">
          <StateNotice
            tone="production"
            title="This did not run"
            body={tab.runError.message}
            live="alert"
            actions={actionsFor(tab.runError.nextAction)}
          />
        </div>
      {/if}

      {#if stale}
        <div class="notice">
          <StateNotice
            tone="review"
            compact
            title="Stale. {targetName} is {connection?.status.kind === 'connected'
              ? 'reconnecting'
              : 'not connected'}."
            body="These rows are from {result?.summary
              ? formatUtc(result.summary.executedAt)
              : 'an earlier run'}. They may be out of date."
            live="status"
            actions={[
              ...(connection
                ? [
                    {
                      label: "Reconnect",
                      onclick: () => void app.connections.connect(connection.id),
                    },
                  ]
                : []),
              {
                label: "Run again",
                onclick: () => void app.runner.run(tab),
                disabled: true,
                reason: "Reconnect first.",
              },
            ]}
          />
        </div>
      {/if}

      {#if !version}
        {#if !tab.runError}
          <div class="empty">
            <StateNotice
              tone="neutral"
              title={tab.isCopy ? "Nothing has run on this copy" : "Nothing has run yet"}
              body="Results appear here after you press {runName}. {commands.get('runStatement')
                .shortcutLabel} runs the statement under the cursor."
            />
          </div>
        {/if}
      {:else if !result}
        <div class="empty">
          <StateNotice
            tone="neutral"
            title="Version {version.version} has no result"
            body="It did not finish, so there are no rows to show. The SQL is kept."
            live="status"
            actions={[...runAgain(version.version, "Reconnect first.")]}
          />
        </div>
      {:else if result.status === "expired"}
        <div class="empty">
          <StateNotice
            tone="review"
            title="This result has expired"
            body="The rows are no longer kept in memory. The query and its settings are unchanged."
            live="status"
            actions={[...runAgain(version.version, `${targetName} is not connected.`)]}
          />
        </div>
      {:else if result.status === "failed"}
        <div class="empty">
          <StateNotice
            tone="production"
            title="The query failed"
            body={result.error?.message ?? "The database reported an error."}
            live="alert"
            actions={actionsFor(result.error?.nextAction)}
          />
        </div>
      {:else if result.status === "loading" && result.rows.loadedCount === 0}
        <p class="empty" role="status">Loading rows.</p>
      {:else if result.status === "ready" && result.rows.rowCount === 0}
        <div class="empty">
          <StateNotice
            tone="neutral"
            title="No rows matched"
            body="The query ran and returned no rows. That is a result, not an error."
          />
        </div>
      {:else if tab.view === "table"}
        {#if result.status === "cancelled"}
          <div class="notice">
            <StateNotice
              tone={result.cancelConfirmed ? "neutral" : "review"}
              compact
              title={result.cancelConfirmed ? "Cancelled" : "Stop requested"}
              body={result.cancelConfirmed
                ? `${formatCount(result.rows.loadedCount)} rows arrived before it stopped.`
                : "The server has not confirmed that the query stopped."}
              live="status"
              actions={[{ label: "Run again", onclick: () => void app.runner.run(tab) }]}
            />
          </div>
        {:else if result.status === "running"}
          <div class="notice">
            <StateNotice
              tone="info"
              compact
              title="Running on {targetName}"
              body="{formatCount(result.rows.loadedCount)} rows so far. {commands.get('cancelQuery')
                .shortcutLabel} stops it."
              live="none"
            />
          </div>
        {/if}
        {#if showsGrid(result)}
          <div class="grid">
            <ResultGrid
              columns={result.columns}
              source={result.rows}
              label="{tab.title}, version {version.version}"
              truncated={truncation}
              {rowHeight}
            />
          </div>
        {/if}
      {:else if chartSpec}
        <div class="chart">
          <ResultChart
            chart={chartSpec}
            columns={result.columns}
            rows={chartRows}
            totalRows={result.rows.rowCount}
            truncated={truncation !== null}
          />
          <details class="rebuild">
            <summary>Change chart</summary>
            <ChartBuilder
              columns={result.columns}
              initial={chartSpec}
              onApply={(spec) => void app.runner.setChart(tab, version.version, spec)}
            />
          </details>
        </div>
      {:else}
        <div class="chart">
          <StateNotice
            tone="neutral"
            title="No chart for this version"
            body="Pick the columns to draw. The table stays as it is."
          />
          <ChartBuilder
            columns={result.columns}
            initial={suggestChart(effectiveColumns)}
            onApply={(spec) => void app.runner.setChart(tab, version.version, spec)}
          />
        </div>
      {/if}
    {/if}
  </div>

  {#if version}
    <ResultProvenance {tab} />
  {/if}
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
  .chart {
    padding: 8px 20px 16px;
    display: grid;
    gap: 12px;
    align-content: start;
  }
  .rebuild summary {
    cursor: pointer;
    min-height: 24px;
    color: var(--mirno-accent);
    font-weight: 600;
  }
</style>
