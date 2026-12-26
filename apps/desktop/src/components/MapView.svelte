<script lang="ts">
  import { ArrowLeft, Minus, Plus } from "@lucide/svelte";
  import { defaults } from "@mirno/contracts";
  import { StateNotice, counted, inert, trackPointer } from "@mirno/views";
  import { tick, untrack } from "svelte";
  import { useApp } from "../context";
  import { announcer } from "../lib/announce.svelte";
  import { relations } from "../lib/explorer/relations";
  import { tableId } from "../lib/explorer/tree";
  import { measureOf } from "../lib/map/area-size";
  import { nameOf } from "../lib/map/area-names";
  import { areasOf, areasOfDatabase } from "../lib/map/areas";
  import { chooseTables, neighbours } from "../lib/map/choose";
  import { layoutMap } from "../lib/map/layout";
  import { tableKey } from "../lib/sql";
  import { MapNaming } from "../lib/state/map-naming.svelte";
  import type { MapTab } from "../lib/state/tabs.svelte";
  import CatalogError from "./CatalogError.svelte";
  import IconButton from "./IconButton.svelte";
  import AreaList from "./map/AreaList.svelte";
  import AreaMap from "./map/AreaMap.svelte";
  import AreaNaming from "./map/AreaNaming.svelte";
  import MapCanvas from "./map/MapCanvas.svelte";

  let { tab }: { tab: MapTab } = $props();
  const app = useApp();
  const howId = $props.id();
  const { dragPx, zoomMin, zoomMax, zoomStep, zoomReadable, areas: areaDefaults } = defaults.map;
  const { mapTablesMax } = defaults.limits;

  const cat = $derived(app.connections.catalogs.get(tab.connectionId));
  const tables = $derived(cat?.catalog?.tables ?? []);
  const next = $derived(neighbours(relations(tables)));
  const chosen = $derived(chooseTables(tables, tab.asked, tab.shown, mapTablesMax));
  const keys = $derived(new Set(chosen.tables.map(tableKey)));
  const drawn = $derived(relations(chosen.tables));
  const layout = $derived(layoutMap(chosen.tables, tab.asked));
  const whole = $derived(chosen.tables.length === tables.length);

  /** The areas of what is on the map as they are found, while it is too much to draw by table. */
  const found = $derived.by(() => {
    if (tab.asked.length > 0) return null;
    const { shown, area } = tab;
    if (shown === null) return areasOfDatabase(tables);
    if (!area || shown.length <= mapTablesMax) return null;
    const inside = new Set(shown);
    const areas = areasOf(
      tables.filter((table) => inside.has(tableKey(table))),
      areaDefaults.most,
    );
    return areas.areas.length > 1 ? areas : null;
  });
  const naming = new MapNaming({
    tab: () => tab,
    found: () => found,
    kept: app.areaNames,
    conversations: app.threads.conversations,
  });
  const overview = $derived(naming.overview);
  const how = $derived(
    overview &&
      `Grouped by foreign keys, and by the first word of the name where a table has none. Larger areas hold more ${measureOf(overview.areas)}.`,
  );
  const divided = $derived(tables.length >= areaDefaults.fromTables);

  $effect(() => {
    app.connections.ensureCatalog(tab.connectionId);
    void app.areaNames.ensure(tab.connectionId);
  });

  let view = $state<"map" | "list">("map");
  let area = $state<HTMLElement>();
  let room = $state({ width: 0, height: 0 });
  const clamp = (value: number) => Math.min(zoomMax, Math.max(zoomMin, value));
  /** The size at which all of it is in the window. */
  const fitting = $derived(
    layout.width === 0 || room.width === 0
      ? 1
      : Math.min(1, clamp(Math.min(room.width / layout.width, room.height / layout.height))),
  );
  /** The table to begin at where not everything can be seen. */
  const start = $derived(tab.about ?? tab.area?.key ?? null);
  const scale = $derived.by(() => {
    if (tab.zoom === "whole") return fitting;
    return tab.zoom ?? (start === null ? fitting : Math.max(fitting, zoomReadable));
  });

  const named = $derived(
    tab.asked
      .map((key) => tables.find((table) => tableKey(table) === key)?.name)
      .filter((name) => name !== undefined),
  );
  /** What the area that is open is called now. */
  const opened = $derived.by(() => {
    const { area: open, shown } = tab;
    if (!open) return null;
    const held = new Set(shown);
    const own = { key: open.key, tables: tables.filter((table) => held.has(tableKey(table))) };
    return (open.nameable ? nameOf(own, naming.names) : null) ?? open.label;
  });
  const title = $derived.by(() => {
    if (tab.area || overview) {
      const within = overview ? ` in ${counted(overview.areas.length, "area", "areas")}` : "";
      const held = counted(tab.shown?.length ?? tables.length, "table", "tables");
      return `${opened === null ? "All " : `${opened}, `}${held}${within}`;
    }
    const count = chosen.tables.length;
    const all = counted(count, "table", "tables");
    if (whole || named.length === 0) return whole ? `All ${all}` : all;
    const others = count - named.length;
    if (others === 0) return named.join(", ");
    return `${named.join(", ")} and ${counted(others, "connected table", "connected tables")}`;
  });

  const connection = $derived(app.connection(tab.connectionId));
  const about = $derived(tables.find((table) => tableKey(table) === tab.about));

  const boxOf = (key: string | null | undefined): HTMLElement | undefined =>
    key && area
      ? [...area.querySelectorAll<HTMLElement>("[data-key]")].find(
          (box) => box.dataset["key"] === key,
        )
      : undefined;

  function centre(box: HTMLElement): void {
    if (!area) return;
    const [own, pane] = [box.getBoundingClientRect(), area.getBoundingClientRect()];
    area.scrollLeft += own.left + own.width / 2 - pane.left - area.clientWidth / 2;
    area.scrollTop += own.top + own.height / 2 - pane.top - area.clientHeight / 2;
  }

  // Also when the map was opened or changed from elsewhere, once it knows its room.
  const ready = $derived(room.width > 0 && layout.width > 0);
  $effect(() => {
    if (!ready || start === null) return;
    untrack(() => {
      const box = boxOf(start);
      if (box) centre(box);
    });
  });

  /** Puts the keyboard on the first area or table. */
  const enter = () => area?.querySelector<HTMLElement>("button.name")?.focus();

  /** Changes what is on the map, says it, and keeps the table in view that it was about. */
  async function change(act: () => void): Promise<void> {
    const before = tab.about ?? tab.area?.key;
    const held = document.activeElement;
    act();
    await tick();
    announcer.say(inert(title));
    if (!area) return;
    const box = boxOf(tab.about) ?? boxOf(before) ?? boxOf(tab.area?.key);
    if (box) centre(box);
    // The keyboard goes on at the table when the button it was on is gone.
    if (held !== document.body && document.activeElement === document.body) {
      const name = box?.querySelector<HTMLElement>("button.name");
      if (name) name.focus();
      else enter();
    }
  }

  function openArea(key: string): void {
    const area = found?.areas.find((candidate) => candidate.key === key);
    if (!area) return;
    const { label, tables: held } = area;
    const nameable = naming.possible;
    naming.forget();
    void change(() => tab.openArea({ key, label, nameable }, held.map(tableKey)));
  }

  const choose = (key: string) =>
    change(() => (key === tab.about ? tab.showAll() : tab.focus(key)));
  const grow = (key: string) =>
    change(() => tab.grow([...new Set([...keys, ...(next.get(key) ?? [])])]));

  /** Whether the press that is ending pulled the map, so that it is no click on a table. */
  let pulled = false;

  /** Pulls the map along, for a mouse without a sideways wheel. */
  function drag(event: PointerEvent): void {
    const pane = event.currentTarget as HTMLElement;
    // The floor covers all of the pane, so that only a scrollbar is the pane itself.
    if (event.button !== 0 || event.target === pane) return;
    const from = { x: event.clientX, y: event.clientY, left: pane.scrollLeft, top: pane.scrollTop };
    pulled = false;
    trackPointer(event, {
      scope: "window",
      onMove: ({ clientX, clientY }) => {
        const by = { x: clientX - from.x, y: clientY - from.y };
        pulled ||= Math.hypot(by.x, by.y) >= dragPx;
        if (!pulled) return;
        pane.scrollLeft = from.left - by.x;
        pane.scrollTop = from.top - by.y;
      },
      // The click comes right after the release.
      onEnd: () => setTimeout(() => (pulled = false)),
    });
  }

  function click(event: MouseEvent): void {
    if (pulled) event.stopPropagation();
  }

  function wheel(event: WheelEvent): void {
    // A pinch arrives as a wheel with the control key. Areas are as large as they can be read.
    if (!event.ctrlKey || overview) return;
    event.preventDefault();
    tab.zoom = clamp(scale * Math.exp(-event.deltaY / 200));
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
      {#if tab.canGoBack}
        <IconButton icon={ArrowLeft} label="Back" onclick={() => void change(() => tab.back())} />
      {/if}
      <h2 title={how}>{inert(title)}</h2>
      {#if !whole && !(overview && !tab.area)}
        <button type="button" class="m-btn small" onclick={() => void change(() => tab.showAll())}>
          {divided ? "Show all areas" : "Show all tables"}
        </button>
      {:else if overview && tables.length <= mapTablesMax}
        <button
          type="button"
          class="m-btn small"
          onclick={() => void change(() => tab.showEvery(tables.map(tableKey)))}
        >
          Show every table
        </button>
      {/if}
      {#if about && connection}
        <button
          type="button"
          class="m-btn small"
          onclick={() => void app.tables.open(connection, about)}
        >
          Show rows
        </button>
        <button
          type="button"
          class="m-btn small"
          onclick={() => app.queries.openSchema(tab.connectionId, tableId(about))}
        >
          Structure
        </button>
      {/if}
      <span class="tools">
        {#if view === "map" && !overview}
          <IconButton
            icon={Minus}
            label="Zoom out"
            disabled={scale <= zoomMin}
            onclick={() => (tab.zoom = clamp(scale - zoomStep))}
          />
          <button
            type="button"
            class="m-btn small percent"
            aria-label="{Math.round(scale * 100)} percent. Fit the map to the window"
            title="Fit the map to the window"
            onclick={() => (tab.zoom = "whole")}
          >
            {Math.round(scale * 100)}%
          </button>
          <IconButton
            icon={Plus}
            label="Zoom in"
            disabled={scale >= zoomMax}
            onclick={() => (tab.zoom = clamp(scale + zoomStep))}
          />
        {/if}
        {#if view === "list" && naming.possible && naming.names.length > 0}
          <button type="button" class="m-btn small" onclick={() => void naming.clearAll()}>
            Clear all names
          </button>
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
    {#if overview}
      <!-- Seen in the list. The picture has it as a description, and its title says it too. -->
      <p id={howId} class={view === "list" ? "cut" : "mirno-sr-only"}>{how}</p>
      {#if naming.possible}<AreaNaming {naming} onLeave={enter} />{/if}
    {:else if chosen.wanted > chosen.tables.length}
      <p class="cut">
        Shows the {chosen.tables.length} tables with the most connections, of {chosen.wanted}.
      </p>
    {/if}
    {#if view === "map"}
      <div
        class="area"
        role="group"
        aria-label="Map of {overview
          ? `${overview.areas.length} areas with ${overview.links.length} connections`
          : `${chosen.tables.length} tables with ${drawn.length} foreign keys`}. The list says the same in words."
        aria-describedby={overview ? howId : undefined}
        bind:this={area}
        bind:clientWidth={room.width}
        bind:clientHeight={room.height}
        onpointerdown={drag}
        onclickcapture={click}
        onwheel={wheel}
      >
        <div class="floor">
          {#if overview}
            <AreaMap
              {overview}
              room={room.width}
              onOpen={openArea}
              onRename={naming.possible ? (key, text) => naming.rename(key, text) : null}
              suggested={naming.suggestedKeys}
            />
          {:else}
            <MapCanvas
              {layout}
              {scale}
              asked={tab.asked}
              hidden={(key) =>
                [...(next.get(key) ?? [])].filter((other) => !keys.has(other)).length}
              onChoose={(key) => void choose(key)}
              onGrow={(key) => void grow(key)}
            />
          {/if}
        </div>
      </div>
      {#if !overview && drawn.length === 0}
        <p class="cut">
          The database has no foreign keys between these tables, so nothing says how they connect.
        </p>
      {/if}
    {:else}
      <div class="list">
        {#if overview}
          <AreaList {overview} onOpen={openArea} />
        {:else if drawn.length === 0}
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
    flex: 1;
    min-height: 0;
    overflow: auto;
    background: var(--mirno-canvas);
    cursor: grab;
  }
  .area:active {
    cursor: grabbing;
  }
  .floor {
    display: flex;
    width: max-content;
    min-width: 100%;
    height: max-content;
    min-height: 100%;
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 16px 16px;
  }
  .list :global(table) {
    width: 100%;
    max-width: 760px;
    border-collapse: collapse;
  }
  .list :global(:is(th, td)) {
    padding: 6px 12px 6px 0;
    border-bottom: 1px solid var(--mirno-rule);
    text-align: left;
  }
  .list :global(th) {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .mono {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
</style>
