<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { inert } from "@mirno/views";
  import { useApp } from "../context";
  import { layoutMap } from "../lib/map/layout";
  import { tableKey } from "../lib/sql";
  import type { UiPart } from "../lib/state/conversation.svelte";
  import MapCanvas from "./map/MapCanvas.svelte";

  /** A map the agent showed, small, where it says so. */
  let { part }: { part: Extract<UiPart, { kind: "map" }> } = $props();
  const app = useApp();
  const { cardTablesMax, cardHeightPx, zoomMin } = defaults.map;

  const connection = $derived(app.connection(part.connectionId));
  const catalog = $derived(app.connections.catalogs.get(part.connectionId)?.catalog ?? null);
  $effect(() => {
    if (connection && !app.connections.catalogs.has(part.connectionId))
      void app.connections.loadCatalog(part.connectionId);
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

<section class="card" aria-label="Map: {inert(title)}">
  <header>
    <p class="title">{inert(title)}</p>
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
  </header>
  <p class="facts">{count}{connection ? ` on ${connection.name}` : ""}</p>
  <div class="picture" bind:clientWidth={width}>
    {#if layout && scale >= zoomMin}<MapCanvas {layout} {scale} {asked} />{/if}
  </div>
</section>

<style>
  .card {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 4px;
    padding: 8px 12px 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-canvas);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .title {
    min-width: 0;
    margin: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .facts {
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .picture {
    overflow: hidden;
  }
</style>
