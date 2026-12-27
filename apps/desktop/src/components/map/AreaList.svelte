<script lang="ts">
  import { counted, inert } from "@mirno/views";
  import { holds } from "../../lib/map/area-size";
  import type { Overview } from "../../lib/map/areas";

  /** What the picture of the areas shows, in words. */
  let { overview, onOpen }: { overview: Overview; onOpen: (key: string) => void } = $props();

  const labels = $derived(new Map(overview.areas.map((area) => [area.key, area.label])));
  const others = (key: string): string =>
    overview.links
      .filter(({ between }) => between.includes(key))
      .sort((a, b) => b.keys - a.keys)
      .map(({ between: [a, b], keys }) => {
        const label = labels.get(a === key ? b : a) ?? "";
        return `${label} (${counted(keys, "foreign key", "foreign keys")})`;
      })
      .join(", ");
</script>

<table>
  <caption class="mirno-sr-only">Areas</caption>
  <thead>
    <tr>
      <th scope="col">Area</th>
      <th scope="col">Holds</th>
      <th scope="col">Connected to</th>
    </tr>
  </thead>
  <tbody>
    {#each overview.areas as area (area.key)}
      <tr>
        <td>
          <button type="button" class="m-btn small" onclick={() => onOpen(area.key)}>
            {inert(area.label)}
          </button>
        </td>
        <td>{holds(area)}</td>
        <td>{inert(others(area.key)) || "No other area"}</td>
      </tr>
    {/each}
  </tbody>
</table>
