<script lang="ts">
  import { TriangleAlert } from "@lucide/svelte";
  import { defaults, type ArtifactId, type ArtifactVersion } from "@mirno/contracts";
  import {
    ResultChart,
    SqlView,
    TargetBadge,
    alignmentFor,
    displayCell,
    formatCount,
    formatDuration,
  } from "@mirno/views";
  import { untrack } from "svelte";
  import { useApp } from "../context";
  import { madeInFront } from "../lib/ask-about";
  import { firstRows } from "../lib/first-rows";
  import type { UiPart } from "../lib/state/conversation.svelte";
  import type { QueryTab } from "../lib/state/tabs.svelte";

  /** A result the agent made, where it says so: what it is, its first rows or its chart. */
  interface Props {
    part: Extract<UiPart, { kind: "artifact" }>;
    /** In the conversation, or in the tab the question was asked from. */
    place?: "conversation" | "tab";
    /** Takes the query into the tab it was asked from. Its SQL is shown then. */
    onUse?: ((version: ArtifactVersion, from: ArtifactId) => void) | undefined;
  }

  let { part, place = "conversation", onUse }: Props = $props();

  const app = useApp();
  const { cardRows, cardColumns } = defaults.agentPane;

  const open = $derived.by((): QueryTab | null => {
    const tab = app.tabs.find(part.artifactId);
    return tab?.kind === "query" ? tab : null;
  });
  /** Closing the tab does not take the answer out of the conversation. */
  let last = $state.raw<QueryTab | null>(null);
  $effect.pre(() => {
    if (open) last = open;
  });
  const tab = $derived(open ?? last);
  const version = $derived(
    (part.version === null
      ? tab?.versions.at(-1)
      : tab?.versions.find((v) => v.version === part.version)) ?? null,
  );
  $effect(() => {
    const wanted = version;
    if (open && wanted) untrack(() => app.runner.ensureResult(open, wanted));
  });

  const result = $derived(tab && version ? (tab.results.get(version.version) ?? null) : null);
  const summary = $derived(result?.summary ?? version?.result ?? null);
  const connection = $derived(tab ? app.connection(tab.connectionId) : null);
  const chart = $derived(result?.status === "ready" ? (version?.chart ?? null) : null);
  const columns = $derived(result?.columns.slice(0, cardColumns) ?? []);
  const rows = $derived(
    result ? firstRows(result.rows, chart ? defaults.charts.maxRows : cardRows) : [],
  );

  /** It is in front already. Drawing it a second time beside itself would only distract. */
  const inFront = $derived(
    open !== null && app.tabs.active === open && open.activeVersion === version?.version,
  );

  /** The tab in front asked for it and shows it, larger. */
  const inTab = $derived.by(() => {
    if (place === "tab") return false;
    return madeInFront(app).some(
      (p) =>
        p.kind === "artifact" && p.artifactId === part.artifactId && p.version === part.version,
    );
  });

  /** What stands in for the rows when there are none to show. */
  const instead = $derived.by(() => {
    if (!tab) return "Open it to see its rows.";
    if (!result) return null;
    switch (result.status) {
      case "failed":
        return result.error?.message ?? "This query did not finish.";
      case "cancelled":
        return "This query was stopped.";
      case "expired":
        return "The rows are not kept any more. Open it to run it again.";
      case "loading":
      case "running":
        return rows.length === 0 ? "Loading rows." : null;
      case "ready":
        return rows.length === 0 ? "No rows." : null;
    }
  });

  const cut = $derived.by(() => {
    if (!summary || !result) return null;
    const parts = [
      summary.rows > rows.length &&
        `${formatCount(rows.length)} of ${formatCount(summary.rows)} rows`,
      result.columns.length > columns.length &&
        `${columns.length} of ${result.columns.length} columns`,
    ].filter((text) => text !== false);
    return parts.length > 0 ? `Shows ${parts.join(" and ")}.` : null;
  });
</script>

<section class="card" aria-label="Result: {part.title}">
  <header>
    <p class="title">{part.title}</p>
    <div class="buttons">
      {#if onUse && version}
        <button
          type="button"
          class="m-btn small primary"
          title="Puts this SQL into the editor of this tab and runs it."
          onclick={() => onUse(version, part.artifactId)}
        >
          Run it here
        </button>
      {/if}
      <button
        type="button"
        class="m-btn small"
        aria-label="Open {part.title}"
        onclick={() => void app.queries.focusArtifact(part.artifactId, part.version)}
      >
        Open
      </button>
    </div>
  </header>
  {#if tab}
    <p class="facts">
      {#if connection}
        <TargetBadge
          environment={connection.environment}
          permission={connection.permission}
          snapshotAt={connection.snapshotAt ?? null}
          name={connection.name}
          showName
          whereOnly
        />
      {:else if tab.removed}
        <span>{tab.removed.name}</span>
      {/if}
      {#if version && version.version > 1}<span>Version {version.version}</span>{/if}
      {#if summary}
        <span>{formatCount(summary.rows)} {summary.rows === 1 ? "row" : "rows"}</span>
        <span>{formatDuration(summary.elapsedMs)}</span>
      {/if}
      {#if summary?.truncated}
        <span class="trunc"><TriangleAlert size={14} aria-hidden="true" /> Truncated</span>
      {/if}
    </p>
  {/if}
  {#if onUse && version}
    <SqlView
      sql={version.sql}
      dialect={connection?.dialect ?? tab?.removed?.dialect ?? null}
      label="SQL of {part.title}"
    />
  {/if}
  {#if inFront}
    <p class="instead">Open beside this conversation.</p>
  {:else if inTab}
    <p class="instead">Shown in the tab beside this conversation.</p>
  {:else if instead}
    <p class="instead">{instead}</p>
  {:else if result && chart}
    <ResultChart
      {chart}
      columns={result.columns}
      {rows}
      totalRows={result.rows.rowCount}
      truncated={summary?.truncated != null}
      cardTitle={part.title}
    />
  {:else if rows.length > 0}
    <table>
      <thead>
        <tr>
          {#each columns as column (column.id)}
            <th scope="col" class={alignmentFor(column)} title={column.name}>{column.name}</th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each rows as row, at (at)}
          <tr>
            {#each columns as column, col (column.id)}
              {const shown = $derived(displayCell(row[col] ?? { t: "null" }))}
              <td
                class={[alignmentFor(column), shown.kind === "null" && "null"]}
                title={shown.description ?? shown.text}
              >
                {shown.text}
              </td>
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
    {#if cut}<p class="cut">{cut}</p>{/if}
  {/if}
</section>

<style>
  .card {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    padding: 8px 12px 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-canvas);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .title {
    min-width: 0;
    margin: 0;
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .buttons {
    display: flex;
    flex: none;
    gap: 8px;
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 12px;
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .trunc {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--mirno-review);
    font-weight: 700;
  }
  .instead,
  .cut {
    margin: 0;
    color: var(--mirno-muted);
  }
  .cut {
    font-size: var(--mirno-text-meta);
  }
  table {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
  }
  th,
  td {
    padding: 4px 8px 4px 0;
    border-bottom: 1px solid var(--mirno-rule);
    overflow: hidden;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  th {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .end {
    text-align: right;
  }
  .null {
    color: var(--mirno-muted);
    font-style: italic;
  }
</style>
