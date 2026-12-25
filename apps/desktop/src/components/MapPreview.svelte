<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { inert } from "@mirno/views";
  import { useApp } from "../context";
  import { layoutMap } from "../lib/map/layout";
  import { tableKey } from "../lib/sql";
  import type { UiPart } from "../lib/state/conversation.svelte";
  import AgentCard from "./AgentCard.svelte";
  import MapCanvas from "./map/MapCanvas.svelte";

  /** A map the agent showed, small, where it says so. */
  let { part }: { part: Extract<UiPart, { kind: "map" }> } = $props();
  const app = useApp();
  const { cardTablesMax, cardHeightPx, zoomMin } = defaults.map;

  const connection = $derived(app.connection(part.connectionId));
  const catalog = $derived(app.connections.catalogOf(part.connectionId));
  $effect(() => {
    app.connections.ensureCatalog(part.connectionId);
  });

  const keys = $derived(new Set(part.tables.map(tableKey)));
  const tables = $derived(catalog?.tables.filter((table) => keys.has(tableKey(table))) ?? []);
  const asked = $derived(part.asked.map(tableKey));
  const layout = $derived(
    tables.length > 0 && tables.length <= cardTablesMax ? layoutMap(tables, asked) : null,
  );
  let width = $state(0);
  const scale = $derived(
    layout ? Math.min(1, width / layout.width, cardHeightPx / layout.height) : 1,
  );

  const title = $derived(
    part.asked.length > 0
      ? `How ${part.asked.map((table) => table.name).join(", ")} ${part.asked.length === 1 ? "connects" : "connect"}`
      : "How the tables connect",
  );
  const count = $derived(`${part.tables.length} ${part.tables.length === 1 ? "table" : "tables"}`);
</script>

<AgentCard kind="Map" title={inert(title)}>
  {#snippet buttons()}
    {#if connection}
      <button
        type="button"
        class="m-btn small"
        aria-label="Open the map"
        onclick={() => app.queries.openMap(part.connectionId, part.asked, part.tables)}
      >
        Open
      </button>
    {/if}
  {/snippet}
  {#snippet facts()}{count}{connection ? ` on ${connection.name}` : ""}{/snippet}
  <div class="picture" bind:clientWidth={width}>
    {#if layout && scale >= zoomMin}<MapCanvas {layout} {scale} {asked} />{/if}
  </div>
</AgentCard>

<style>
  .picture {
    overflow: hidden;
  }
</style>
