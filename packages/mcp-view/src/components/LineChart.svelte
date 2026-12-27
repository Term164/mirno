<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { inert, seriesStyle, type SeriesModel } from "@mirno/views/plain";
  import { axisDate, compactNumber } from "../format";
  import { HEIGHT, LEFT, layoutLines, markerPath } from "../linechart";

  let { model }: { model: SeriesModel } = $props();

  const LABEL_CHARS = defaults.lineChart.endLabelChars;

  let width = $state(320);

  const layout = $derived(layoutLines(model, width));
  const colour = (index: number) => `var(--mirno-${seriesStyle(index).colour})`;
  const dash = (index: number) => seriesStyle(index).dash.join(" ") || undefined;
</script>

<div class="chart" bind:clientWidth={width}>
  {#if !layout.direct}
    <ul class="legend" aria-hidden="true">
      {#each layout.lines as line, i (i)}
        <li>
          <svg width="28" height="12" viewBox="0 0 28 12" aria-hidden="true">
            <path
              d="M0 6H28"
              stroke={colour(i)}
              stroke-width="2"
              stroke-dasharray={dash(i)}
              fill="none"
            />
            <path
              d={markerPath(seriesStyle(i).marker, 14, 6)}
              fill={colour(i)}
              stroke={colour(i)}
              stroke-width="1.5"
            />
          </svg>
          <span>{line.name}</span>
        </li>
      {/each}
    </ul>
  {/if}
  <svg
    {width}
    height={HEIGHT}
    viewBox="0 0 {width} {HEIGHT}"
    role="img"
    aria-label={inert(model.summary)}
  >
    {#each layout.ticks as tick (tick.value)}
      <line
        x1={LEFT}
        x2={LEFT + layout.plotW}
        y1={tick.y}
        y2={tick.y}
        stroke={tick.value === 0 ? "var(--mirno-edge)" : "var(--mirno-rule)"}
        stroke-width={tick.value === 0 ? 1.5 : 1}
      />
      <text class="tick" x={LEFT - 6} y={tick.y} text-anchor="end" dominant-baseline="middle">
        {compactNumber(tick.value)}
      </text>
    {/each}
    {#each layout.xLabels as label (label.index)}
      <text class="tick" x={label.x} y={HEIGHT - 8} text-anchor="middle">
        {axisDate(inert(model.categories[label.index] ?? ""))}
      </text>
    {/each}
    {#each layout.lines as line, i (i)}
      <path
        d={line.path}
        fill="none"
        stroke={colour(i)}
        stroke-width="2"
        stroke-dasharray={dash(i)}
        stroke-linejoin="round"
        stroke-linecap="round"
      />
      {#if layout.showMarkers}
        {#each line.points as point (point.index)}
          <path
            d={markerPath(seriesStyle(i).marker, point.x, point.y)}
            fill="var(--mirno-surface)"
            stroke={colour(i)}
            stroke-width="1.75"
          />
        {/each}
      {/if}
    {/each}
    {#if layout.direct}
      {#each layout.endLabels as item (item.index)}
        <text
          class="end"
          x={LEFT + layout.plotW + 8}
          y={item.y}
          dominant-baseline="middle"
          fill="var(--mirno-ink)"
        >
          {item.name.length > LABEL_CHARS
            ? `${item.name.slice(0, LABEL_CHARS - 1)}\u2026`
            : item.name}
        </text>
      {/each}
    {/if}
  </svg>
</div>

<style>
  .chart {
    padding: var(--mirno-space-2) 0 0;
    background: var(--mirno-surface);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    animation: reveal var(--mirno-duration-chart) var(--mirno-ease);
    min-width: 0;
  }
  svg {
    display: block;
    max-width: 100%;
  }
  .tick {
    font-size: var(--mirno-text-meta);
    fill: var(--mirno-muted);
    font-variant-numeric: tabular-nums;
  }
  .end {
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mirno-space-1) var(--mirno-space-3);
    list-style: none;
    margin: 0 0 var(--mirno-space-1);
    padding: 0 var(--mirno-space-1);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    color: var(--mirno-ink);
  }
  .legend li {
    display: inline-flex;
    align-items: center;
    gap: var(--mirno-space-1);
  }
  @keyframes reveal {
    from {
      opacity: 0;
    }
  }
</style>
