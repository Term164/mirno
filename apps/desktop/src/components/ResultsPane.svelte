<script lang="ts">
  import { showsGrid } from "../lib/grid-visibility";
  import { TriangleAlert } from "@lucide/svelte";
  import type { Cell, ChartSpec, NextAction, ResultView, ServiceError } from "@mirno/contracts";
  import { defaults } from "@mirno/contracts";
  import {
    PagedRows,
    ProvenanceLine,
    ResultChart,
    ResultGrid,
    SqlView,
    StateNotice,
    formatCount,
    formatDuration,
    formatUtc,
    type NoticeAction,
  } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { NEXT_ACTION_LABELS } from "../lib/next-actions";
  import { useCommands } from "../lib/commands/commands.svelte";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { suggestChart } from "../lib/suggest";
  import ChartBuilder from "./ChartBuilder.svelte";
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
  // The editor already shows this version's SQL, so it is shown once: View SQL goes to the editor.
  const sameSql = $derived(version !== null && version.sql === tab.sql);
  function toggleSql(): void {
    if (sameSql) tab.focus.request();
    else tab.sqlOpen = !tab.sqlOpen;
  }
  const stale = $derived(result !== null && result.status === "ready" && !connected);
  const rowHeight = $derived(
    prefs.density === "comfortable"
      ? defaults.grid.comfortableRowHeightPx
      : defaults.grid.rowHeightPx,
  );

  const views: { id: ResultView; label: string }[] = [
    { id: "table", label: "Table" },
    { id: "chart", label: "Chart" },
    { id: "explain", label: "Explain" },
  ];

  function onTabKey(event: KeyboardEvent, index: number): void {
    const next =
      event.key === "ArrowRight" ? index + 1 : event.key === "ArrowLeft" ? index - 1 : null;
    if (next === null) return;
    event.preventDefault();
    const target = views[(next + views.length) % views.length];
    if (target) {
      tab.chooseView(target.id);
      queueMicrotask(() => document.getElementById(`view-${tab.id}-${target.id}`)?.focus());
    }
  }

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

  function actionFor(action: NextAction | undefined, error: ServiceError): NoticeAction[] {
    if (!action) return [];
    const label = NEXT_ACTION_LABELS[action];
    if (!label) return [];
    const make = (onclick: () => void): NoticeAction[] => [{ label, onclick }];
    switch (action) {
      case "retry":
      case "runAgain":
        return make(() =>
          tab.activeVersion
            ? void app.runner.runVersionAgain(tab, tab.activeVersion)
            : void app.runner.run(tab),
        );
      case "reconnect":
        return connection ? make(() => void app.connections.connect(connection.id)) : [];
      case "editSql":
        return make(() => tab.focus.request());
      case "fillBindings":
        return make(() => (tab.missingBindings = true));
      case "copyToCurrentRevision":
        return make(() => void app.queries.copyTabTo(tab, tab.connectionId));
      case "openProviderSetup":
        return make(() => ui.openSettings("providers"));
      default:
        void error;
        return [];
    }
  }

  function runAgain(versionNumber: number, why: string): NoticeAction[] {
    return [
      connected
        ? { label: "Run again", onclick: () => void app.runner.runVersionAgain(tab, versionNumber) }
        : { label: "Run again", onclick: () => undefined, disabled: true, reason: why },
    ];
  }

  const rowsText = $derived.by(() => {
    const summary = result?.summary;
    if (result?.status === "running") return `${formatCount(result.rows.loadedCount)} rows so far`;
    if (!summary) return null;
    return `${formatCount(summary.rows)} ${summary.rows === 1 ? "row" : "rows"}`;
  });

  // Computed columns have no declared type, so the suggestion reads what the loaded values are.
  const effectiveColumns = $derived.by(() => {
    if (!result) return [];
    void result.rows.revision;
    void result.rows.rowCount;
    return result.rows.types.read(result.columns, result.rows);
  });

  const truncation = $derived(result?.summary?.truncated ?? null);

  function origin(): string {
    if (!version?.messageId) return "you";
    for (const conversation of app.threads.conversations.values()) {
      const message = conversation.messages.find((m) => m.id === version.messageId);
      if (message) return message.author ?? "an agent";
    }
    return "an agent";
  }

  async function openSource(): Promise<void> {
    const threadId = tab.artifact.threadId;
    if (threadId) await app.threads.open(threadId);
  }

  const targetName = $derived(connection?.name ?? "Unknown connection");
  const runName = $derived(connection ? `Run on ${connection.name}` : "Run");
</script>

<div class="pane">
  <div class="head">
    <div class="views" role="tablist" aria-label="Result view">
      {#each views as view, index (view.id)}
        <button
          id="view-{tab.id}-{view.id}"
          type="button"
          role="tab"
          class="vtab"
          aria-selected={tab.view === view.id}
          aria-controls="view-panel-{tab.id}"
          tabindex={tab.view === view.id ? 0 : -1}
          onclick={() => tab.chooseView(view.id)}
          onkeydown={(e) => onTabKey(e, index)}
        >
          {view.label}
        </button>
      {/each}
    </div>
    <p class="figures">
      {#if rowsText}<span>{rowsText}</span>{/if}
      {#if result?.summary}<span aria-hidden="true">·</span><span>
          {formatDuration(result.summary.elapsedMs)}
        </span>{/if}
      {#if truncation}
        <span class="trunc"><TriangleAlert size={14} aria-hidden="true" /> Truncated</span>
      {/if}
    </p>
  </div>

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
            actions={actionFor(tab.runError.nextAction, tab.runError)}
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
            actions={actionFor(
              result.error?.nextAction,
              result.error ?? { code: "INTERNAL", message: "" },
            )}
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
    <div class="prov">
      <ProvenanceLine
        version={version.version}
        {targetName}
        revision={result?.summary?.target.revision ?? tab.artifact.target.revision}
        generatedAt={result?.summary?.executedAt ?? version.createdAt}
        origin={version.messageId ? origin() : null}
        note={version.note}
        sqlOpen={tab.sqlOpen && !sameSql}
        onToggleSql={toggleSql}
        onOpenMessage={version.messageId && tab.artifact.threadId
          ? () => void openSource()
          : undefined}
      />
      {#if tab.sqlOpen && !sameSql && connection}
        <div class="sqlbox">
          <SqlView
            sql={version.sql}
            dialect={connection.dialect}
            label="SQL for version {version.version}"
          />
          <button type="button" class="load" onclick={() => tab.setSql(version.sql)}>
            Load this SQL into the editor
          </button>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .pane {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex: none;
    padding: 0 20px;
    min-height: 40px;
  }
  .views {
    display: flex;
    gap: 16px;
  }
  .vtab {
    min-height: 40px;
    padding: 0;
    border: 0;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-chat);
    font-weight: 500;
  }
  .vtab:hover {
    color: var(--mirno-ink);
  }
  .vtab[aria-selected="true"] {
    color: var(--mirno-accent);
    border-bottom-color: var(--mirno-accent);
    font-weight: 600;
  }
  .figures {
    display: flex;
    align-items: center;
    gap: 8px;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    color: var(--mirno-muted);
  }
  .trunc {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0 6px;
    border: 1px solid var(--mirno-review);
    border-radius: var(--mirno-radius-control);
    color: var(--mirno-review);
    font-family: var(--mirno-font-sans);
    font-weight: 700;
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
  .prov {
    flex: none;
    padding: 4px 20px 8px;
    border-top: 1px solid var(--mirno-rule);
  }
  .sqlbox {
    margin-top: 4px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-canvas);
    max-height: 180px;
    overflow: auto;
  }
  .load {
    margin: 4px 8px 8px;
    min-height: 24px;
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
</style>
