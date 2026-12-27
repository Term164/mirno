<script lang="ts">
  import type { ChartSpec, ChartType, ResultColumn } from "@mirno/contracts";
  import { CHART_NEEDS } from "@mirno/views";

  interface Props {
    columns: readonly ResultColumn[];
    initial: ChartSpec | null;
    onApply: (spec: ChartSpec) => void;
  }

  let { columns, initial, onApply }: Props = $props();

  // Each field starts from the suggestion and follows it when it changes. The person can overwrite it.
  let chart = $derived<ChartType>(initial?.chart ?? "bar");
  let x = $derived(initial?.xColumnId ?? columns[0]?.id ?? "");
  let y = $derived(initial?.yColumnId ?? columns[1]?.id ?? columns[0]?.id ?? "");
  let measure = $derived(initial?.measure ?? "");

  let series = $derived(initial?.seriesColumnId ?? "");

  const TYPES: readonly [ChartType, string][] = [
    ["bar", "Bars, sorted"],
    ["line", "Line, over time"],
    ["area", "Area, over time"],
    ["stacked", "Stacked bars"],
    ["share", "Shares of 100%"],
    ["scatter", "Scatter, two numbers"],
    ["histogram", "Histogram, how values spread"],
    ["heatmap", "Heatmap, two categories"],
    ["number", "Single number"],
  ];
  const needs = $derived(CHART_NEEDS[chart]);
  const nameOf = (id: string) => columns.find((c) => c.id === id)?.name ?? "";
  const title = $derived.by(() => {
    if (chart === "histogram") return `How ${nameOf(y)} spreads`;
    if (chart === "number") return nameOf(y);
    if (chart === "scatter") return `${nameOf(y)} against ${nameOf(x)}`;
    return `${nameOf(y)} by ${nameOf(x)}`;
  });

  function apply(event: SubmitEvent): void {
    event.preventDefault();
    onApply({
      chart,
      ...(needs.x ? { xColumnId: x } : {}),
      yColumnId: y,
      ...(needs.series !== "none" && series !== "" ? { seriesColumnId: series } : {}),
      title,
      measure: measure.trim() === "" ? nameOf(y) : measure.trim(),
    });
  }
</script>

{#snippet options()}
  {#each columns as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
{/snippet}

<form class="builder" onsubmit={apply} aria-label="Chart settings">
  <label>
    Type
    <select class="m-input" bind:value={chart}>
      {#each TYPES as [type, label] (type)}<option value={type}>{label}</option>{/each}
    </select>
  </label>
  <label>
    {chart === "histogram" || chart === "number" ? "Values" : "Measure"}
    <select class="m-input" bind:value={y}>{@render options()}</select>
  </label>
  {#if needs.x}
    <label>
      {chart === "scatter" ? "Against" : chart === "heatmap" ? "Columns" : "By"}
      <select class="m-input" bind:value={x}>{@render options()}</select>
    </label>
  {/if}
  {#if needs.series !== "none"}
    <label>
      {chart === "heatmap" ? "Rows" : "Split by"}
      <select class="m-input" bind:value={series} required={needs.series === "required"}>
        <option value="">{needs.series === "required" ? "Choose a column" : "Nothing"}</option>
        {@render options()}
      </select>
    </label>
  {/if}
  <label class="wide">
    What it measures
    <input class="m-input" bind:value={measure} placeholder="Absolute change, two weeks in UTC" />
  </label>
  <button type="submit" class="m-btn primary">Draw chart</button>
</form>

<style>
  .builder {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 8px 12px;
    margin-top: 8px;
  }
  label {
    display: grid;
    gap: 2px;
    font-size: var(--mirno-text-meta);
    color: var(--mirno-muted);
    font-weight: 600;
  }
  .m-input {
    font-weight: 400;
  }
  .wide {
    flex: 1;
    min-width: 200px;
  }
</style>
