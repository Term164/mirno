<script lang="ts">
  import { Minus, Plus } from "@lucide/svelte";
  import { defaults } from "@mirno/contracts";
  import { StateNotice, inert, trackPointer } from "@mirno/views";
  import { useApp } from "../context";
  import { relations } from "../lib/explorer/relations";
  import { tableId } from "../lib/explorer/tree";
  import { chooseTables, neighbours } from "../lib/map/choose";
  import { layoutMap } from "../lib/map/layout";
  import { tableKey } from "../lib/sql";
  import type { MapTab } from "../lib/state/tabs.svelte";
  import CatalogError from "./CatalogError.svelte";
  import IconButton from "./IconButton.svelte";
  import MapCanvas from "./map/MapCanvas.svelte";

  let { tab }: { tab: MapTab } = $props();
  const app = useApp();
  const { zoomMin, zoomMax, zoomStep } = defaults.map;

  const cat = $derived(app.connections.catalogs.get(tab.connectionId));
  const tables = $derived(cat?.catalog?.tables ?? []);
  const next = $derived(neighbours(relations(tables)));
  const chosen = $derived(chooseTables(tables, tab.asked, tab.shown, defaults.limits.mapTablesMax));
  const keys = $derived(new Set(chosen.tables.map(tableKey)));
  const drawn = $derived(relations(chosen.tables));
  const layout = $derived(layoutMap(chosen.tables, tab.asked));
  const whole = $derived(chosen.tables.length === tables.length);

  $effect(() => {
    if (!app.connections.catalogs.has(tab.connectionId))
      void app.connections.loadCatalog(tab.connectionId);
  });

  let view = $state<"map" | "list">("map");
  let room = $state({ width: 0, height: 0 });
  /** Null while the map fits itself to its room. */
  let zoom = $state<number | null>(null);
  const clamp = (value: number) => Math.min(zoomMax, Math.max(zoomMin, value));
  const fitting = $derived(
    layout.width === 0 || room.width === 0
      ? 1
      : Math.min(1, clamp(Math.min(room.width / layout.width, room.height / layout.height))),
  );
  const scale = $derived(zoom ?? fitting);

  const named = $derived(
    tab.asked
      .map((key) => tables.find((table) => tableKey(table) === key)?.name)
      .filter((name) => name !== undefined),
  );
  const title = $derived.by(() => {
    const count = chosen.tables.length;
    const all = `${count} ${count === 1 ? "table" : "tables"}`;
    if (whole || named.length === 0) return whole ? `All ${all}` : all;
    const others = count - named.length;
    if (others === 0) return named.join(", ");
    return `${named.join(", ")} and ${others} connected ${others === 1 ? "table" : "tables"}`;
  });

  function grow(key: string): void {
    tab.shown = [...new Set([...keys, ...(next.get(key) ?? [])])];
  }

  function open(key: string): void {
    const table = tables.find((candidate) => tableKey(candidate) === key);
    if (table) app.queries.openSchema(tab.connectionId, tableId(table));
  }

  /** Pulls the map along, for a mouse without a sideways wheel. */
  function drag(event: PointerEvent): void {
    const area = event.currentTarget as HTMLElement;
    if (event.button !== 0 || (event.target as Element).closest(".box")) return;
    const from = { x: event.clientX + area.scrollLeft, y: event.clientY + area.scrollTop };
    trackPointer(event, {
      onMove: (move) => {
        area.scrollLeft = from.x - move.clientX;
        area.scrollTop = from.y - move.clientY;
      },
    });
  }

  function wheel(event: WheelEvent): void {
    // A pinch arrives as a wheel with the control key.
    if (!event.ctrlKey) return;
    event.preventDefault();
    zoom = clamp(scale * Math.exp(-event.deltaY / 200));
  }
</script>

<div class="map">
  {#if cat?.status === "loading" && tables.length === 0}
    <p class="wait" role="status">Reading the schema.</p>
  {:else if cat?.status === "error"}
    <div class="wait">
      <CatalogError
        message={cat.error?.message}
        onRetry={() => void app.connections.loadCatalog(tab.connectionId, true)}
      />
    </div>
  {:else if chosen.tables.length === 0}
    <div class="wait">
      <StateNotice
        tone="neutral"
        title="No tables to draw"
        body="The tables of this map are not in the index any more. Refresh it in the Explorer."
      />
    </div>
  {:else}
    <header>
      <h2>{inert(title)}</h2>
      {#if !whole}
        <button
          type="button"
          class="m-btn small"
          onclick={() => {
            tab.asked = [];
            tab.shown = null;
            zoom = null;
          }}
        >
          Show all tables
        </button>
      {/if}
      <span class="tools">
        {#if view === "map"}
          <IconButton
            icon={Minus}
            label="Zoom out"
            disabled={scale <= zoomMin}
            onclick={() => (zoom = clamp(scale - zoomStep))}
          />
          <button
            type="button"
            class="m-btn small percent"
            aria-label="{Math.round(scale * 100)} percent. Fit the map to the window"
            title="Fit the map to the window"
            onclick={() => (zoom = null)}
          >
            {Math.round(scale * 100)}%
          </button>
          <IconButton
            icon={Plus}
            label="Zoom in"
            disabled={scale >= zoomMax}
            onclick={() => (zoom = clamp(scale + zoomStep))}
          />
        {/if}
        <button
          type="button"
          class="m-btn small"
          aria-pressed={view === "list"}
          onclick={() => (view = view === "map" ? "list" : "map")}
        >
          As a list
        </button>
      </span>
    </header>
    {#if chosen.wanted > chosen.tables.length}
      <p class="cut">
        Shows the {chosen.tables.length} tables with the most connections, of {chosen.wanted}.
      </p>
    {/if}
    {#if view === "map"}
      <div
        class="area"
        role="group"
        aria-label="Map of {chosen.tables
          .length} tables with {drawn.length} foreign keys. The list says the same in words."
        bind:clientWidth={room.width}
        bind:clientHeight={room.height}
        onpointerdown={drag}
        onwheel={wheel}
      >
        <MapCanvas
          {layout}
          {scale}
          asked={tab.asked}
          hidden={(key) => [...(next.get(key) ?? [])].filter((other) => !keys.has(other)).length}
          onOpen={open}
          onGrow={grow}
        />
      </div>
      {#if drawn.length === 0}
        <p class="cut">
          The database has no foreign keys between these tables, so nothing says how they connect.
        </p>
      {/if}
    {:else}
      <div class="list">
        {#if drawn.length === 0}
          <p>No foreign keys between these tables.</p>
        {:else}
          <table>
            <caption class="mirno-sr-only">Foreign keys</caption>
            <thead>
              <tr>
                <th scope="col">Table</th>
                <th scope="col">Column</th>
                <th scope="col">Points at</th>
                <th scope="col">Column</th>
              </tr>
            </thead>
            <tbody>
              {#each drawn as { from, to, key }, at (at)}
                <tr>
                  <td>{inert(from.name)}</td>
                  <td class="mono">{inert(key.columns.join(", "))}</td>
                  <td>{inert(to.name)}</td>
                  <td class="mono">{inert(key.referencedColumns.join(", "))}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </div>
    {/if}
  {/if}
</div>

<style>
  .map {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  .wait {
    margin: 0;
    padding: 24px;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    padding: 12px 16px;
  }
  h2 {
    min-width: 0;
    margin: 0;
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    overflow-wrap: anywhere;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: auto;
  }
  .percent {
    min-width: 56px;
    justify-content: center;
    font-variant-numeric: tabular-nums;
  }
  .m-btn[aria-pressed="true"] {
    background: var(--mirno-selected);
  }
  .cut {
    margin: 0;
    padding: 0 16px 12px;
    color: var(--mirno-muted);
  }
  .area {
    display: flex;
    flex: 1;
    min-height: 0;
    overflow: auto;
    background: var(--mirno-canvas);
    cursor: grab;
  }
  .area:active {
    cursor: grabbing;
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 16px 16px;
  }
  table {
    width: 100%;
    max-width: 760px;
    border-collapse: collapse;
  }
  th,
  td {
    padding: 6px 12px 6px 0;
    border-bottom: 1px solid var(--mirno-rule);
    text-align: left;
  }
  th {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .mono {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
</style>
