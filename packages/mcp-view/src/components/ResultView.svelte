<script lang="ts">
  import ChartBar from "@lucide/svelte/icons/chart-bar";
  import ChartLine from "@lucide/svelte/icons/chart-line";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import Table from "@lucide/svelte/icons/table";
  import { inert } from "@mirno/views/plain";
  import { cellText, executedText } from "../format";
  import type { ViewResult } from "../load";
  import BarChart from "./BarChart.svelte";
  import DataGrid from "./DataGrid.svelte";
  import LineChart from "./LineChart.svelte";
  import TargetLine from "./TargetLine.svelte";

  let {
    result,
    locale,
    rowLimit,
    openInMirno,
  }: {
    result: ViewResult;
    locale: string | undefined;
    rowLimit: number;
    /** Brings Mirno forward with the tab. Null when there is no tab. Resolves to what went wrong. */
    openInMirno: (() => Promise<string | null>) | null;
  } = $props();

  const model = $derived(result.chart?.kind === "ok" ? result.chart.model : null);
  const refused = $derived(result.chart?.kind === "refused" ? result.chart.reason : null);
  let chosen = $state<"table" | "chart" | null>(null);
  const mode = $derived(model === null ? "table" : (chosen ?? result.view));
  const executed = $derived(
    result.executedAt === null ? null : executedText(result.executedAt, locale),
  );
  const count = $derived(result.rowCount.toLocaleString("en-US"));

  let opening = $state(false);
  let openFailure = $state<string | null>(null);

  async function open(ask: () => Promise<string | null>): Promise<void> {
    opening = true;
    openFailure = null;
    openFailure = await ask();
    opening = false;
  }
</script>

<article class="view" aria-labelledby="title">
  <header>
    <TargetLine target={result.target} sample={result.sample} />
    <h1 id="title">{inert(result.title)}</h1>
  </header>

  {#if model !== null}
    <div class="switch" role="tablist" aria-label="Result view">
      <button
        type="button"
        role="tab"
        id="tab-chart"
        aria-selected={mode === "chart"}
        aria-controls="panel"
        tabindex={mode === "chart" ? 0 : -1}
        onclick={() => (chosen = "chart")}
        onkeydown={(event) => {
          if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
            chosen = "table";
            queueMicrotask(() => document.getElementById("tab-table")?.focus());
          }
        }}
      >
        {#if model.type === "bar"}<ChartBar size={16} aria-hidden="true" />{:else}<ChartLine
            size={16}
            aria-hidden="true"
          />{/if}
        Chart
      </button>
      <button
        type="button"
        role="tab"
        id="tab-table"
        aria-selected={mode === "table"}
        aria-controls="panel"
        tabindex={mode === "table" ? 0 : -1}
        onclick={() => (chosen = "table")}
        onkeydown={(event) => {
          if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
            chosen = "chart";
            queueMicrotask(() => document.getElementById("tab-chart")?.focus());
          }
        }}
      >
        <Table size={16} aria-hidden="true" />
        Table
      </button>
    </div>
  {/if}

  <section
    id="panel"
    role={model === null ? undefined : "tabpanel"}
    aria-labelledby={model === null ? undefined : mode === "chart" ? "tab-chart" : "tab-table"}
  >
    {#if mode === "chart" && model !== null}
      <p class="measure">{inert(model.measure)}</p>
      {#if model.type === "bar"}
        <BarChart {model} />
      {:else}
        <LineChart {model} {locale} />
      {/if}
      {#each model.notes as note (note)}
        <p class="measure below">{note}</p>
      {/each}
    {:else}
      <DataGrid {result} limit={rowLimit} />
    {/if}
  </section>

  {#if refused !== null}
    <p class="note">{inert(refused)}</p>
  {/if}
  <p class="facts">
    {count}
    {result.rowCount === 1 ? "row" : "rows"}{executed === null ? "" : ` \u00b7 ${executed}`}
  </p>
  {#if result.note !== null}
    <p class="note">{inert(result.note)}</p>
  {/if}

  <details>
    <summary>SQL</summary>
    <pre><code>{inert(result.sql.replaceAll("\r\n", "\n"))}</code></pre>
    {#if result.params.length > 0}
      <dl class="params">
        {#each result.params as param, i (i)}
          <dt>{inert(param.label)}</dt>
          <dd>{param.value === null ? "not set" : cellText(param.value)}</dd>
        {/each}
      </dl>
    {/if}
  </details>

  <footer>
    {#if openInMirno !== null}
      <button type="button" disabled={opening} onclick={() => void open(openInMirno)}>
        <ExternalLink size={16} aria-hidden="true" />
        Open in Mirno
      </button>
    {/if}
    <p class="handoff">
      {result.sample
        ? "Sample data. Open Mirno to work with your own databases."
        : "Nothing can be changed from here."}
    </p>
    {#if openFailure !== null}
      <p class="failure" role="alert">{inert(openFailure)}</p>
    {/if}
  </footer>
</article>

<style>
  .view {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--mirno-space-3);
    padding: var(--mirno-space-3);
    min-width: 0;
  }
  .view > :global(*) {
    min-width: 0;
  }
  header {
    display: grid;
    gap: var(--mirno-space-2);
  }
  h1 {
    margin: 0;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
    overflow-wrap: anywhere;
  }
  .switch {
    display: inline-flex;
    justify-self: start;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    overflow: hidden;
  }
  .switch button {
    display: inline-flex;
    align-items: center;
    gap: var(--mirno-space-1);
    min-height: 28px;
    padding: 2px var(--mirno-space-3);
    border: 0;
    background: transparent;
    color: var(--mirno-ink);
    font: inherit;
    font-size: var(--mirno-text-ui);
    cursor: pointer;
    transition: background var(--mirno-duration-hover);
  }
  .switch button + button {
    border-left: 1px solid var(--mirno-edge);
  }
  .switch button:hover {
    background: var(--mirno-hover);
  }
  .switch button[aria-selected="true"] {
    background: var(--mirno-selected);
    color: var(--mirno-ink);
    font-weight: 600;
  }
  .measure {
    margin: 0 0 var(--mirno-space-1);
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .below {
    margin: var(--mirno-space-1) 0 0;
  }
  .facts,
  .note,
  .handoff {
    margin: 0;
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    color: var(--mirno-muted);
  }
  .note {
    color: var(--mirno-ink);
  }
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2) var(--mirno-space-3);
  }
  footer button {
    display: inline-flex;
    align-items: center;
    gap: var(--mirno-space-1);
    min-height: 28px;
    padding: 2px var(--mirno-space-3);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font: inherit;
    font-size: var(--mirno-text-ui);
    cursor: pointer;
  }
  footer button:hover:not(:disabled) {
    background: var(--mirno-hover);
  }
  footer button:disabled {
    color: var(--mirno-muted);
    cursor: default;
  }
  .failure {
    flex-basis: 100%;
    margin: 0;
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  details {
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
  summary {
    cursor: pointer;
    padding: 2px var(--mirno-space-3);
    min-height: 28px;
    display: flex;
    align-items: center;
    font-size: var(--mirno-text-ui);
    font-weight: 600;
  }
  .params {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 2px var(--mirno-space-3);
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-top: 1px solid var(--mirno-rule);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  dt {
    color: var(--mirno-muted);
    overflow-wrap: anywhere;
  }
  dd {
    margin: 0;
    font-family: var(--mirno-font-mono);
    overflow-wrap: anywhere;
  }
  pre {
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-top: 1px solid var(--mirno-rule);
    overflow-x: auto;
    max-width: 100%;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
    line-height: var(--mirno-leading-code);
    tab-size: 2;
  }
</style>
