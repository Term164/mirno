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
  import { resultNotices, type NoticeSpec } from "../lib/rules/result-state";
  import { useCommands } from "../lib/commands/commands.svelte";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { suggestChart } from "../lib/suggest";
  import ChartBuilder from "./ChartBuilder.svelte";
  import EditBar from "./EditBar.svelte";
  import OtherEdits from "./OtherEdits.svelte";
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

  // Computed columns have no declared type, so the suggestion reads what the loaded values are.
  const effectiveColumns = $derived.by(() => {
    if (!result) return [];
    void result.rows.revision;
    void result.rows.rowCount;
    return result.rows.types.read(result.columns, result.rows);
  });

  /** Rows that are still coming in, or stopped half way, are only read. */
  const editing = $derived(
    result?.status === "ready" ? { rules: result.editing, edits: result.edits } : undefined,
  );
  $effect(() => {
    if (tab.view === "table" && result?.status === "ready") void app.proposals.checkEditing(result);
  });

  const truncation = $derived(result?.summary?.truncated ?? null);

  const runName = $derived(connection ? `Run on ${connection.name}` : "Run");

  const notices = $derived(
    resultNotices({
      view: tab.view,
      runError: tab.runError,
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

  function buttonsFor(spec: NoticeSpec): NoticeAction[] {
    const own = spec.buttons.map((button): NoticeAction => {
      const effect = button.effect;
      const onclick =
        effect.kind === "reconnect"
          ? () => connection && void app.connections.connect(connection.id)
          : effect.kind === "run"
            ? () => void app.runner.run(tab)
            : () => void app.runner.runVersionAgain(tab, effect.version);
      return button.disabled === null
        ? { label: button.label, onclick }
        : {
            label: button.label,
            onclick: () => undefined,
            disabled: true,
            reason: button.disabled,
          };
    });
    return [...own, ...actionsFor(spec.followUp)];
  }
</script>

{#snippet placed(spec: NoticeSpec)}
  <StateNotice
    tone={spec.tone}
    title={spec.title}
    body={spec.body}
    live={spec.live}
    compact={spec.compact}
    actions={buttonsFor(spec)}
  />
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
      {#each notices.filter((n) => n.slot === "empty") as notice (notice.spec.title)}
        <div class="empty">{@render placed(notice.spec)}</div>
      {/each}

      {#if !version || !result || notices.some((n) => n.slot === "empty")}
        <!-- The notices above say it. -->
      {:else if result.status === "loading" && result.rows.loadedCount === 0}
        <p class="empty" role="status">Loading rows.</p>
      {:else if tab.view === "table"}
        {#if showsGrid(result)}
          <div class="grid">
            <ResultGrid
              columns={result.columns}
              source={result.rows}
              label="{tab.title}, version {version.version}"
              truncated={truncation}
              {rowHeight}
              {editing}
            />
          </div>
          <EditBar {result} />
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
    min-height: var(--mirno-hit);
    color: var(--mirno-accent);
    font-weight: 600;
  }
</style>
