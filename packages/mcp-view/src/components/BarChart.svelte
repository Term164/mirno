<script lang="ts">
  import type { SeriesModel } from "@mirno/views/plain";
  import { inert } from "@mirno/views/plain";

  let { model }: { model: SeriesModel } = $props();

  const values = $derived(
    model.series.flatMap((one) => one.points.map((p) => p.value)).filter(Number.isFinite),
  );
  const low = $derived(values.reduce((one, two) => Math.min(one, two), 0));
  const high = $derived(values.reduce((one, two) => Math.max(one, two), 0));
  const span = $derived(high - low || 1);
  const zero = $derived((-low / span) * 100);
  const single = $derived(model.series.length === 1);

  /** One row for each category and series. Only the first of a category has its name. */
  const bars = $derived(
    model.categories.flatMap((category, at) =>
      model.series.map((one, series) => {
        const point = one.points[at];
        const value = point && Number.isFinite(point.value) ? point.value : 0;
        const width = (Math.abs(value) / span) * 100;
        return {
          label: series === 0 ? inert(category) : "",
          text: point?.label ?? "",
          series,
          negative: value < 0,
          left: value >= 0 ? zero : zero - width,
          width,
        };
      }),
    ),
  );
</script>

<div class="chart" role="img" aria-label={inert(model.summary)}>
  {#if !single}
    <ul class="legend" aria-hidden="true">
      {#each model.series as one, series (series)}
        <li><span class="swatch bar" data-series={series}></span>{inert(one.name)}</li>
      {/each}
    </ul>
  {/if}
  <ol class="rows" aria-hidden="true">
    {#each bars as bar, i (i)}
      <li class={["row", { grouped: !single, first: bar.series === 0 }]}>
        <span class="label" title={bar.label}>{bar.label}</span>
        <span class="track">
          <span class="axis" style:left="{zero}%"></span>
          <span
            class={["bar", { negative: single && bar.negative }]}
            data-series={bar.series}
            style:left="{bar.left}%"
            style:width="{bar.width}%"
          ></span>
        </span>
        <span class="value">{bar.text}</span>
      </li>
    {/each}
  </ol>
</div>

<style>
  .chart {
    padding: var(--mirno-space-2) var(--mirno-space-3);
    background: var(--mirno-surface);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    animation: reveal var(--mirno-duration-chart) var(--mirno-ease);
  }
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--mirno-space-1);
  }
  .row {
    display: grid;
    grid-template-columns: minmax(48px, 30%) minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--mirno-space-2);
    min-height: var(--mirno-hit);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  .row.grouped {
    min-height: 18px;
  }
  .row.grouped.first:not(:first-child) {
    margin-top: var(--mirno-space-1);
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mirno-space-1) var(--mirno-space-3);
    list-style: none;
    margin: 0 0 var(--mirno-space-2);
    padding: 0;
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .legend li {
    display: inline-flex;
    align-items: center;
    gap: var(--mirno-space-1);
  }
  .swatch.bar {
    position: static;
    width: 20px;
    height: 10px;
  }
  .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--mirno-ink);
  }
  .track {
    position: relative;
    height: 16px;
  }
  .axis {
    position: absolute;
    top: -2px;
    bottom: -2px;
    width: 2px;
    margin-left: -1px;
    background: var(--mirno-edge);
  }
  .bar {
    position: absolute;
    top: 2px;
    bottom: 2px;
    min-width: 0;
    background: var(--mirno-accent);
    border-radius: 2px;
  }
  .bar[data-series="1"] {
    background: repeating-linear-gradient(
      45deg,
      var(--mirno-info) 0 4px,
      var(--mirno-surface) 4px 6px
    );
    outline: 1px solid var(--mirno-info);
    outline-offset: -1px;
  }
  .bar[data-series="2"] {
    background: repeating-linear-gradient(
      90deg,
      var(--mirno-review) 0 3px,
      var(--mirno-surface) 3px 6px
    );
    outline: 1px solid var(--mirno-review);
    outline-offset: -1px;
  }
  .bar.negative {
    background: repeating-linear-gradient(
      135deg,
      var(--mirno-accent) 0 3px,
      var(--mirno-surface) 3px 6px
    );
    outline: 1px solid var(--mirno-accent);
    outline-offset: -1px;
  }
  .value {
    min-width: 4ch;
    text-align: right;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--mirno-ink);
  }
  @keyframes reveal {
    from {
      opacity: 0;
    }
  }
</style>
