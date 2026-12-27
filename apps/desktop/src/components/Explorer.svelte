<script lang="ts">
  import { DropdownMenu } from "bits-ui";
  import {
    ChevronDown,
    ChevronRight,
    CornerUpLeft,
    Group,
    Hash,
    Key,
    Link2,
    ListTree,
    RefreshCw,
    Search,
    ShieldCheck,
    SquareFunction,
    Table2,
    TableProperties,
    Tag,
    Waypoints,
    Zap,
  } from "@lucide/svelte";
  import { assertNever, type CatalogTable } from "@mirno/contracts";
  import { TargetBadge, inert } from "@mirno/views";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import {
    buildTree,
    filterCatalog,
    firstSchemaId,
    foundCount,
    openWith,
    tableId,
    treeKey,
    type NodeKind,
    type TreeNode,
  } from "../lib/explorer/tree";
  import { relativeTime } from "../lib/dates";
  import { withNames } from "../lib/map/area-names";
  import { areasOfDatabase } from "../lib/map/areas";
  import { prefs } from "../lib/prefs.svelte";
  import CatalogError from "./CatalogError.svelte";
  import ConnectionChoices from "./ConnectionChoices.svelte";
  import IconButton from "./IconButton.svelte";

  const app = useApp();
  const commands = useCommands();

  const connection = $derived(app.exploredConnection);
  const cat = $derived(connection ? app.connections.catalogs.get(connection.id) : undefined);
  const catalog = $derived(cat?.catalog ?? null);

  let open = $state(new Set<string>());
  let focused = $state<string | null>(null);

  $effect(() => {
    app.connections.ensureCatalog(connection?.id);
    if (connection) void app.areaNames.ensure(connection.id);
  });

  /** The same areas as on the map, by the same names. A small database has none. */
  const overview = $derived(catalog && areasOfDatabase(catalog.tables));
  const areas = $derived(
    overview && connection && !prefs.explorerByName
      ? withNames(overview, app.areaNames.of(connection.id)).areas
      : null,
  );

  let filter = $state("");
  const shownOpen = $derived(openWith(catalog, open, filter, areas));
  const nodes = $derived(buildTree(catalog, shownOpen, filter, areas));
  const found = $derived(foundCount(filterCatalog(catalog, filter, areas)));

  $effect(() => {
    // Open the first schema once the catalog arrives.
    const first = firstSchemaId(catalog);
    if (first && open.size === 0) open = new Set([first]);
  });

  function toggle(id: string): void {
    const next = new Set(open);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    open = next;
  }

  function onKey(event: KeyboardEvent, index: number): void {
    const action = treeKey(nodes, index, event.key, shownOpen);
    if (action.kind === "none") return;
    event.preventDefault();
    switch (action.kind) {
      case "focus": {
        const id = action.id;
        focused = id;
        queueMicrotask(() => document.getElementById(`node-${CSS.escape(id)}`)?.focus());
        break;
      }
      case "toggle":
        toggle(action.id);
        break;
      case "activate":
        activate(action.node);
        break;
      default:
        assertNever(action, "explorer key action");
    }
  }

  /** What stands in front of a name. A column has none, unless it is part of the key. */
  const ICONS: Partial<Record<NodeKind, typeof Table2>> = {
    table: Table2,
    index: ListTree,
    fk: Link2,
    incoming: CornerUpLeft,
    check: ShieldCheck,
    trigger: Zap,
    routine: SquareFunction,
    type: Tag,
    sequence: Hash,
  };
  const iconOf = (node: TreeNode) =>
    node.kind === "column" && node.badges.includes("key") ? Key : ICONS[node.kind];

  /** Read out for the kinds that only an icon tells apart. */
  const KIND_WORDS: Partial<Record<NodeKind, string>> = {
    area: "Area",
    index: "Index",
    fk: "Foreign key",
    incoming: "Referenced by",
  };

  /** A table shows its rows. What has children opens or closes. The rest is told in Structure. */
  function activate(node: TreeNode): void {
    if (node.kind === "table" && node.table && connection) {
      void app.tables.open(connection, node.table);
    } else if (node.expandable) {
      toggle(node.id);
    } else if (node.opens && connection) {
      app.queries.openSchema(connection.id, node.opens);
    }
  }

  function structure(table: CatalogTable): void {
    if (connection) app.queries.openSchema(connection.id, tableId(table));
  }

  function map(tables: readonly CatalogTable[]): void {
    if (connection) app.queries.openMap(connection.id, tables);
  }
</script>

<div class="explorer">
  {#if app.projectConnections.length === 0}
    <p class="mirno-empty">This project has no connections, so there is nothing to explore yet.</p>
    <button
      type="button"
      class="m-btn add-first"
      onclick={() => void commands.get("addConnection").run()}
    >
      Add a connection
    </button>
  {:else}
    <div class="which">
      <DropdownMenu.Root>
        <DropdownMenu.Trigger class="explorer-pick">
          {#if connection}
            <TargetBadge
              environment={connection.environment}
              permission={connection.permission}
              snapshotAt={connection.snapshotAt ?? null}
              name={connection.name}
              showName
            />
          {/if}
          <span class="mirno-sr-only">. Connection to explore</span>
          <ChevronDown size={14} aria-hidden="true" />
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content class="mirno-menu" align="start" sideOffset={4}>
            <ConnectionChoices
              chosen={connection?.id}
              onChoose={(id) => (app.workspace.exploredId = id)}
            />
            <DropdownMenu.Separator class="mirno-menu-sep" />
            <DropdownMenu.Item
              class="mirno-menu-item"
              onSelect={() => void commands.get("addConnection").run()}
            >
              Add a connection…
            </DropdownMenu.Item>
            {#if connection?.userDefined}
              <DropdownMenu.Item
                class="mirno-menu-item"
                onSelect={() =>
                  void app.openSetup({
                    projectId: connection.projectId,
                    connectionId: connection.id,
                  })}
              >
                Edit {connection.name}…
              </DropdownMenu.Item>
            {:else if connection}
              <p class="mirno-menu-note">
                Sample connections come with Mirno and cannot be edited.
              </p>
            {/if}
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
    </div>
    <div class="fresh">
      {#if catalog}
        <span>
          Indexed {relativeTime(catalog.indexedAt, app.clock.now)}{cat?.status === "loading"
            ? " · refreshing"
            : ""}
        </span>
      {/if}
      {#if overview}
        <IconButton
          icon={Group}
          label="Group tables by area"
          pressed={!prefs.explorerByName}
          onclick={() => prefs.setExplorerByName(!prefs.explorerByName)}
        />
      {/if}
      {#if catalog && catalog.tables.length > 0}
        <IconButton
          icon={Waypoints}
          label="Show how the tables of {connection?.name ?? 'this connection'} connect"
          onclick={() => map([])}
        />
      {/if}
      <IconButton
        icon={RefreshCw}
        label="Refresh the index for {connection?.name ?? 'this connection'}"
        disabled={!connection || cat?.status === "loading"}
        onclick={() => connection && void app.connections.loadCatalog(connection.id, true)}
      />
    </div>
    {#if cat?.status === "loading" && !catalog}
      <p class="mirno-empty" role="status">Reading the schema.</p>
    {:else if cat?.status === "error"}
      <CatalogError
        message={cat.error?.message}
        compact
        onRetry={() => connection && void app.connections.loadCatalog(connection.id, true)}
      />
    {/if}

    {#if catalog}
      <label class="find">
        <Search size={14} aria-hidden="true" />
        <input
          type="search"
          class="find-input"
          placeholder="Filter by name"
          aria-label="Filter by name"
          bind:value={filter}
          onkeydown={(e) => {
            if (e.key === "Escape" && filter !== "") {
              e.stopPropagation();
              filter = "";
            }
          }}
        />
      </label>
      {#if filter.trim() !== "" && found === 0}
        <p class="mirno-empty" role="status">Nothing in this database has that in its name.</p>
      {/if}
      <div role="tree" aria-label="Schema of {connection?.name}" class="tree">
        {#each nodes as node, index (node.id)}
          <div
            id="node-{node.id}"
            class={["node", focused === node.id && "selected"]}
            role="treeitem"
            aria-level={node.level}
            aria-selected={focused === node.id}
            aria-expanded={node.expandable ? shownOpen.has(node.id) : undefined}
            tabindex={focused === node.id || (focused === null && index === 0) ? 0 : -1}
            style:padding-left="{(node.level - 1) * 14 + 4}px"
            title={node.table
              ? node.table.comment
                ? `${inert(node.table.name)}. ${inert(node.table.comment)}`
                : inert(node.table.name)
              : undefined}
            onfocus={() => (focused = node.id)}
            onkeydown={(e) => onKey(e, index)}
            onclick={() => {
              focused = node.id;
              activate(node);
            }}
          >
            {#if node.expandable}
              <!-- The row itself takes the keys. This is the same action for a pointer. -->
              <span
                class="twisty"
                role="presentation"
                onclick={(e) => {
                  e.stopPropagation();
                  focused = node.id;
                  toggle(node.id);
                }}
              >
                {#if shownOpen.has(node.id)}<ChevronDown
                    size={14}
                    aria-hidden="true"
                  />{:else}<ChevronRight size={14} aria-hidden="true" />{/if}
              </span>
            {:else}
              <span class="twisty" aria-hidden="true"></span>
            {/if}
            {const Icon = $derived(iconOf(node))}
            {#if Icon}<Icon size={14} aria-hidden="true" />{/if}
            {#if KIND_WORDS[node.kind]}<span class="mirno-sr-only">
                {KIND_WORDS[node.kind]}:
              </span>{/if}
            <span class="label">{inert(node.label)}</span>
            {#each node.badges as badge (badge)}<span class="badge">{badge}</span>{/each}
            <span class="detail">{inert(node.detail)}</span>
            {#if node.area}
              <button
                type="button"
                class="structure"
                tabindex="-1"
                aria-label="Show {inert(node.area.label)} on the map"
                title="Show {inert(node.area.label)} on the map"
                onclick={(e) => {
                  e.stopPropagation();
                  if (connection && node.area) app.queries.openArea(connection.id, node.area);
                }}
              >
                <Waypoints size={14} aria-hidden="true" />
              </button>
            {/if}
            {#if node.table}
              <button
                type="button"
                class="structure"
                tabindex="-1"
                aria-label="Map of {inert(node.table.name)}"
                title="Map of {inert(node.table.name)}"
                onclick={(e) => {
                  e.stopPropagation();
                  map([node.table as CatalogTable]);
                }}
              >
                <Waypoints size={14} aria-hidden="true" />
              </button>
              <button
                type="button"
                class="structure"
                tabindex="-1"
                aria-label="Structure of {inert(node.table.name)}"
                title="Structure of {inert(node.table.name)}"
                onclick={(e) => {
                  e.stopPropagation();
                  structure(node.table as CatalogTable);
                }}
              >
                <TableProperties size={14} aria-hidden="true" />
              </button>
            {/if}
          </div>
        {/each}
      </div>
      {#if catalog.objects.incomplete && filter.trim() === ""}
        <p class="incomplete">{catalog.objects.incomplete}</p>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .which {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  :global(.explorer-pick) {
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: var(--mirno-row-height);
    min-width: 0;
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
  }
  .fresh > span {
    flex: 1;
  }
  :global(.explorer-pick > svg) {
    flex: none;
  }
  /* A narrow pane has no room for "Production dump · 18 Dec snapshot" on one line. */
  :global(.explorer-pick .badge) {
    flex-wrap: wrap;
    row-gap: 0;
  }
  .fresh {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    padding: 0 0 4px 4px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .incomplete {
    margin: 8px 0 0;
    padding: 0 8px 8px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .node {
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 26px;
    padding-right: 4px;
    border-radius: var(--mirno-radius-control);
    cursor: default;
    white-space: nowrap;
  }
  .node:hover {
    background: var(--mirno-hover);
  }
  .node.selected {
    background: var(--mirno-selected);
  }
  .twisty {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 18px;
    align-self: stretch;
    color: var(--mirno-muted);
  }
  .twisty[role="presentation"]:hover {
    color: var(--mirno-ink);
  }
  .node :global(svg) {
    flex: none;
  }
  /* The name gives way first, so the row count next to it stays whole. */
  .label {
    flex: 0 1 auto;
    min-width: 3ch;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .detail {
    flex: 0 1000 auto;
    min-width: 0;
    margin-left: auto;
    padding-left: 8px;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .node[aria-level="2"] .detail {
    flex: none;
  }
  .find {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: var(--mirno-row-height);
    margin-bottom: 8px;
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-muted);
  }
  .find:focus-within {
    outline: 2px solid var(--mirno-accent);
    outline-offset: 1px;
  }
  .find-input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    color: var(--mirno-ink);
    font: inherit;
  }
  .badge {
    padding: 0 4px;
    border: 1px solid var(--mirno-edge);
    border-radius: 3px;
    color: var(--mirno-muted);
    font-size: 11px;
    line-height: 14px;
  }
  .structure {
    display: none;
    flex: none;
    width: var(--mirno-hit);
    height: var(--mirno-hit);
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
  }
  .node:hover .structure,
  .node:focus-within .structure {
    display: inline-flex;
  }
  .structure:hover {
    color: var(--mirno-ink);
    background: var(--mirno-active);
  }
  .add-first {
    margin: 0 var(--mirno-space-3);
    color: var(--mirno-accent);
  }
</style>
