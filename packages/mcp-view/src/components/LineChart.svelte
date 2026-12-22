<script lang="ts">
  import type { LineModel } from "../chart";
  import { plain, shortDate } from "../format";

  let {
    model,
    summary,
    locale,
  }: { model: LineModel; summary: string; locale: string | undefined } = $props();

  const COLORS = [
    "var(--mirno-accent)",
    "var(--mirno-info)",
    "var(--mirno-review)",
    "var(--mirno-ink)",
    "var(--mirno-muted)",
  ];
  const DASHES = ["", "7 3", "2 3", "10 3 2 3", "1 4"];
  const HEIGHT = 220;
  const TOP = 12;
  const BOTTOM = 28;
  const LEFT = 40;
  const LABEL_ROOM = 80;
  const MIN_LABEL_WIDTH = 440;
  const X_LABEL_SPACING = 56;
  const TICKS = 4;

  let width = $state(320);

  const direct = $derived(width >= MIN_LABEL_WIDTH);
  const right = $derived(direct ? LABEL_ROOM : 12);
  const plotW = $derived(Math.max(40, width - LEFT - right));
  const plotH = HEIGHT - TOP - BOTTOM;
  const count = $derived(model.labels.length);
  const showMarkers = $derived(count <= 24);

  function x(index: number): number {
    return count === 1 ? LEFT + plotW / 2 : LEFT + (index * plotW) / (count - 1);
  }
  function y(value: number): number {
    return TOP + plotH - (value / model.max) * plotH;
  }

  const ticks = $derived(Array.from({ length: TICKS + 1 }, (_, k) => (model.max * k) / TICKS));
  const step = $derived(
    Math.max(1, Math.ceil(count / Math.max(1, Math.floor(plotW / X_LABEL_SPACING)))),
  );

  function path(values: (number | null)[]): string {
    let d = "";
    let open = false;
    values.forEach((value, i) => {
      if (value === null) {
        open = false;
        return;
      }
      d += `${open ? "L" : "M"}${x(i).toFixed(1)} ${y(value).toFixed(1)}`;
      open = true;
    });
    return d;
  }

  function marker(shape: number, cx: number, cy: number): string {
    const r = 3.5;
    switch (shape % 5) {
      case 0:
        return `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;
      case 1:
        return `M${cx - r} ${cy - r}h${2 * r}v${2 * r}h${-2 * r}z`;
      case 2:
        return `M${cx} ${cy - r - 0.5}l${r + 0.5} ${2 * r + 1}h${-2 * (r + 0.5)}z`;
      case 3:
        return `M${cx} ${cy - r - 1}l${r + 1} ${r + 1}l${-r - 1} ${r + 1}l${-r - 1} ${-r - 1}z`;
      default:
        return `M${cx - r} ${cy}h${2 * r}M${cx} ${cy - r}v${2 * r}`;
    }
  }

  /** End labels sit at the last point of each line, pushed apart so they never overlap. */
  const endLabels = $derived.by(() => {
    const items = model.series
      .map((series, index) => {
        let last = -1;
        series.values.forEach((value, i) => {
          if (value !== null) last = i;
        });
        const value = last < 0 ? null : series.values[last];
        return {
          index,
          name: series.name,
          y: value === null || value === undefined ? null : y(value),
        };
      })
      .filter((item): item is { index: number; name: string; y: number } => item.y !== null)
      .sort((a, b) => a.y - b.y);
    const GAP = 14;
    for (let i = 1; i < items.length; i += 1) {
      const previous = items[i - 1];
      const current = items[i];
      if (previous !== undefined && current !== undefined && current.y - previous.y < GAP) {
        current.y = previous.y + GAP;
      }
    }
    return items;
  });
</script>

<div class="chart" bind:clientWidth={width}>
  {#if !direct}
    <ul class="legend" aria-hidden="true">
      {#each model.series as series, i (i)}
        <li>
          <svg width="28" height="12" viewBox="0 0 28 12" aria-hidden="true">
            <path
              d="M0 6H28"
              stroke={COLORS[i % COLORS.length]}
              stroke-width="2"
              stroke-dasharray={DASHES[i % DASHES.length]}
              fill="none"
            />
            <path
              d={marker(i, 14, 6)}
              fill={COLORS[i % COLORS.length]}
              stroke={COLORS[i % COLORS.length]}
              stroke-width="1.5"
            />
          </svg>
          <span>{series.name}</span>
        </li>
      {/each}
    </ul>
  {/if}
  <svg {width} height={HEIGHT} viewBox="0 0 {width} {HEIGHT}" role="img" aria-label={summary}>
    {#each ticks as tick, k (k)}
      <line
        x1={LEFT}
        x2={LEFT + plotW}
        y1={y(tick)}
        y2={y(tick)}
        stroke={k === 0 ? "var(--mirno-edge)" : "var(--mirno-rule)"}
        stroke-width={k === 0 ? 1.5 : 1}
      />
      <text class="tick" x={LEFT - 6} y={y(tick)} text-anchor="end" dominant-baseline="middle">
        {plain(Math.round(tick * 100) / 100)}
      </text>
    {/each}
    {#each model.labels as label, i (i)}
      {#if i % step === 0}
        <text class="tick" x={x(i)} y={HEIGHT - 8} text-anchor="middle">
          {shortDate(label, locale)}
        </text>
      {/if}
    {/each}
    {#each model.series as series, i (i)}
      <path
        d={path(series.values)}
        fill="none"
        stroke={COLORS[i % COLORS.length]}
        stroke-width="2"
        stroke-dasharray={DASHES[i % DASHES.length]}
        stroke-linejoin="round"
        stroke-linecap="round"
      />
      {#if showMarkers}
        {#each series.values as value, p (p)}
          {#if value !== null}
            <path
              d={marker(i, x(p), y(value))}
              fill={i % 5 === 4 ? "none" : "var(--mirno-surface)"}
              stroke={COLORS[i % COLORS.length]}
              stroke-width="1.75"
            />
          {/if}
        {/each}
      {/if}
    {/each}
    {#if direct}
      {#each endLabels as item (item.index)}
        <text
          class="end"
          x={LEFT + plotW + 8}
          y={item.y}
          dominant-baseline="middle"
          fill="var(--mirno-ink)"
        >
          {item.name.length > 11 ? `${item.name.slice(0, 10)}\u2026` : item.name}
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
