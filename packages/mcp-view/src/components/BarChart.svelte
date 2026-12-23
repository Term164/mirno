<script lang="ts">
  import type { BarModel } from "../chart";
  import { plain, signed } from "../format";

  let { model, summary }: { model: BarModel; summary: string } = $props();

  const span = $derived(model.max - model.min || 1);
  const zero = $derived((-model.min / span) * 100);
  const hasNegative = $derived(model.min < 0);

  const bars = $derived(
    model.data.map((datum) => {
      const width = (Math.abs(datum.value) / span) * 100;
      return {
        label: datum.label,
        text: hasNegative ? signed(datum.value) : plain(datum.value),
        negative: datum.value < 0,
        left: datum.value >= 0 ? zero : zero - width,
        width,
      };
    }),
  );
</script>

<div class="chart" role="img" aria-label={summary}>
  <ol class="rows" aria-hidden="true">
    {#each bars as bar, i (i)}
      <li class="row">
        <span class="label" title={bar.label}>{bar.label}</span>
        <span class="track">
          <span class="axis" style:left="{zero}%"></span>
          <span
            class={bar.negative ? "bar negative" : "bar"}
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
    min-height: 24px;
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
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
