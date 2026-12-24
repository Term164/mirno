<script lang="ts">
  import type { Cell, ChartSpec, ResultColumn } from "@mirno/contracts";
  import type { ECharts } from "echarts/core";
  import { onMount } from "svelte";
  import { buildChartModel } from "../chart/model";
  import { buildOption, chartHeight, type ChartPalette } from "../chart/option";
  import ChartKey from "./ChartKey.svelte";
  import StateNotice from "./StateNotice.svelte";

  interface Props {
    chart: ChartSpec;
    columns: readonly ResultColumn[];
    rows: readonly (readonly Cell[])[];
    /** Rows the result has. More than `rows` holds means some are not drawn. */
    totalRows?: number;
    /** The result itself was cut off at a limit. */
    truncated?: boolean;
    /**
     * The title of the card the chart is in. A card says things once: the same title is not drawn
     * again, and the summary is for a screen reader only.
     */
    cardTitle?: string;
  }

  let { chart, columns, rows, totalRows, truncated = false, cardTitle }: Props = $props();

  let host = $state<HTMLDivElement>();
  let instance: ECharts | undefined;
  let themeTick = $state(0);
  let openChart = $state.raw<(typeof import("../chart/draw"))["openChart"]>();
  let failed = $state(false);

  const built = $derived(buildChartModel(chart, columns, rows, { totalRows, truncated }));
  /** What the library draws. A single number is only text. */
  const drawn = $derived(built.kind === "ok" && built.model.type !== "number" ? built.model : null);
  const height = $derived(drawn ? chartHeight(drawn) : 0);

  function palette(element: HTMLElement): ChartPalette {
    const style = getComputedStyle(element);
    const read = (name: string) => style.getPropertyValue(name).trim();
    return {
      ink: read("--mirno-ink"),
      muted: read("--mirno-muted"),
      rule: read("--mirno-rule"),
      surface: read("--mirno-surface"),
      accent: read("--mirno-accent"),
      info: read("--mirno-info"),
      review: read("--mirno-review"),
      fontFamily: style.fontFamily,
    };
  }

  onMount(() => {
    const bump = () => (themeTick += 1);
    const media = matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", bump);
    const observer = new MutationObserver(bump);
    observer.observe(document.documentElement, {
      attributes: true,
      // The first says light or dark, the second which theme of that kind.
      attributeFilter: ["data-theme", "data-theme-id"],
    });
    return () => {
      media.removeEventListener("change", bump);
      observer.disconnect();
    };
  });

  // The plot keeps its height while the library loads, so nothing moves when the chart appears.
  $effect(() => {
    if (!drawn || openChart || failed) return;
    import("../chart/draw").then(
      (module) => (openChart = module.openChart),
      () => (failed = true),
    );
  });

  $effect(() => {
    void themeTick;
    if (!drawn || !host || !openChart) {
      instance?.dispose();
      instance = undefined;
      return;
    }
    const element = host;
    if (!instance) {
      instance = openChart(element);
    }
    const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
    instance.setOption(buildOption(drawn, palette(element), !reduce), true);
    instance.resize({ height });
    const watcher = new ResizeObserver(() => instance?.resize());
    watcher.observe(element);
    return () => watcher.disconnect();
  });

  $effect(() => () => {
    instance?.dispose();
    instance = undefined;
  });
</script>

{#if built.kind === "refused"}
  <StateNotice
    tone="neutral"
    title="This result cannot be charted"
    body={built.reason}
    live="status"
  />
{:else}
  {const model = $derived(built.model)}
  <figure class="figure">
    <figcaption>
      {#if model.title !== cardTitle}<span class="title">{model.title}</span>{/if}
      <span class="measure">{model.measure}</span>
    </figcaption>
    {#if model.type === "number"}
      <p class="number">{model.value}</p>
    {:else if failed}
      <StateNotice
        tone="neutral"
        title="The chart could not be drawn"
        body="Show as table has its values."
        live="status"
      />
    {:else}
      <ChartKey {model} />
      <div
        class="plot"
        bind:this={host}
        style:height="{height}px"
        role="img"
        aria-label={model.summary}
      ></div>
    {/if}
    {#if cardTitle === undefined && drawn}<p class="summary">{model.summary}</p>{/if}
    {#each model.notes as note (note)}<p class="note">{note}</p>{/each}
    {#if drawn}<details class="alt">
        <summary>Show as table</summary>
        <table>
          <caption class="mirno-sr-only">{model.title}. {model.measure}</caption>
          <thead>
            <tr>
              {#each model.table.headers as header, i (i)}<th
                  scope="col"
                  class={i > 0 ? "num" : undefined}
                >
                  {header}
                </th>{/each}
            </tr>
          </thead>
          <tbody>
            {#each model.table.rows as row, r (r)}
              <tr>
                {#each row as value, i (i)}
                  {#if i === 0}<th scope="row">{value}</th>{:else}<td class="num">{value}</td>{/if}
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </details>{/if}
  </figure>
{/if}

<style>
  .figure {
    margin: 0;
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    color: var(--mirno-ink);
    animation: reveal var(--mirno-duration-chart) var(--mirno-ease);
  }
  @keyframes reveal {
    from {
      opacity: 0;
    }
  }
  figcaption {
    display: flex;
    flex-direction: column;
    margin-bottom: var(--mirno-space-2);
  }
  .title {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
  }
  .measure {
    color: var(--mirno-muted);
  }
  .number {
    margin: 0;
    font-size: 48px;
    font-weight: 600;
    line-height: 56px;
    overflow-wrap: anywhere;
  }
  .plot {
    width: 100%;
  }
  .summary,
  .note {
    margin: var(--mirno-space-2) 0 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .alt {
    margin-top: var(--mirno-space-3);
  }
  summary {
    cursor: pointer;
    min-height: var(--mirno-hit);
    display: inline-flex;
    align-items: center;
    color: var(--mirno-accent);
    font-weight: 600;
    border-radius: var(--mirno-radius-control);
  }
  summary:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
  table {
    border-collapse: collapse;
    margin-top: var(--mirno-space-2);
    min-width: 260px;
  }
  th,
  td {
    padding: 4px 16px 4px 0;
    text-align: left;
    border-bottom: 1px solid var(--mirno-rule);
    font-weight: 400;
  }
  thead th {
    color: var(--mirno-muted);
    font-weight: 600;
  }
  tbody th {
    font-weight: 500;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
</style>
