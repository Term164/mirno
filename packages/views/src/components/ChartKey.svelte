<script lang="ts">
  import type { ChartModel } from "../chart/model";
  import { MARKER_TEXT, seriesFill, seriesStyle } from "../chart/style";

  /** Which colour and mark belongs to which series, for charts that do not name them at the data. */
  let { model }: { model: ChartModel } = $props();

  const names = $derived.by((): string[] => {
    if (model.type === "scatter") return model.groups.map((group) => group.name);
    if (model.type === "bar" || model.type === "stacked" || model.type === "share")
      return model.series.map((series) => series.name);
    return model.type === "area" ? model.series.map((series) => series.name) : [];
  });
  const marked = $derived(model.type === "scatter" || model.type === "area");
</script>

{#if names.length > 1}
  <ul aria-label="Key">
    {#each names as name, index (name)}
      {const { colour, marker } = $derived(seriesStyle(index))}
      <li>
        {#if marked}
          <span class="mark" style:color="var(--mirno-{colour})" aria-hidden="true">
            {MARKER_TEXT[marker]}
          </span>
        {:else}
          {const { swatch } = $derived(seriesFill(index))}
          <span
            class="swatch"
            style:background="{swatch ? `${swatch}, ` : ''}var(--mirno-{colour})"
            aria-hidden="true"
          ></span>
        {/if}
        {name}
      </li>
    {/each}
  </ul>
{/if}

<style>
  ul {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 16px;
    margin: 0 0 var(--mirno-space-2);
    padding: 0;
    list-style: none;
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  li {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .swatch {
    flex: none;
    width: 14px;
    height: 14px;
    border-radius: 3px;
  }
  .mark {
    flex: none;
  }
</style>
