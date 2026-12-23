<script lang="ts">
  import type { ChartSpec, ChartType, ResultColumn } from "@mirno/contracts";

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

  const xName = $derived(columns.find((c) => c.id === x)?.name ?? "");
  const yName = $derived(columns.find((c) => c.id === y)?.name ?? "");

  function apply(event: SubmitEvent): void {
    event.preventDefault();
    onApply({
      chart,
      xColumnId: x,
      yColumnId: y,
      title: `${yName} by ${xName}`,
      measure: measure.trim() === "" ? yName : measure.trim(),
    });
  }
</script>

<form class="builder" onsubmit={apply} aria-label="Chart settings">
  <label>
    Type
    <select class="m-input" bind:value={chart}>
      <option value="bar">Bar, sorted</option>
      <option value="line">Line, over time</option>
    </select>
  </label>
  <label>
    Horizontal
    <select class="m-input" bind:value={x}>
      {#each columns as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
    </select>
  </label>
  <label>
    Measure
    <select class="m-input" bind:value={y}>
      {#each columns as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
    </select>
  </label>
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
