<script lang="ts">
  import { DropdownMenu } from "bits-ui";
  import {
    Check,
    ChevronDown,
    ChevronRight,
    Key,
    Link2,
    RefreshCw,
    SquarePen,
    TableProperties,
  } from "@lucide/svelte";
  import type { CatalogTable } from "@mirno/contracts";
  import { StateNotice, TargetBadge, formatCount } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { relativeTime } from "../lib/dates";
  import { previewQuery } from "../lib/sql";
  import IconButton from "./IconButton.svelte";

  const app = useApp();
  const commands = useCommands();
  const ui = useUi();

  const connection = $derived(app.connection(ui.explorerConnectionId) ?? app.defaultConnection);
  const cat = $derived(connection ? app.connections.catalogs.get(connection.id) : undefined);
  const catalog = $derived(cat?.catalog ?? null);

  let open = $state(new Set<string>());
  let focused = $state<string | null>(null);

  $effect(() => {
    if (connection && !app.connections.catalogs.has(connection.id))
      void app.connections.loadCatalog(connection.id);
  });

  interface Node {
    id: string;
    level: number;
    kind: "schema" | "table" | "column" | "index" | "fk";
    label: string;
    detail: string;
    expandable: boolean;
    table?: CatalogTable;
    badges: string[];
  }

  const nodes = $derived.by((): Node[] => {
    const out: Node[] = [];
    if (!catalog) return out;
    const schemas = [...new Set(catalog.tables.map((t) => t.schema))];
    for (const schema of schemas) {
      const sid = `s:${schema}`;
      out.push({
        id: sid,
        level: 1,
        kind: "schema",
        label: schema,
        detail: "",
        expandable: true,
        badges: [],
      });
      if (!open.has(sid)) continue;
      for (const table of catalog.tables.filter((t) => t.schema === schema)) {
        const tid = `t:${schema}.${table.name}`;
        out.push({
          id: tid,
          level: 2,
          kind: "table",
          label: table.name,
          detail:
            table.kind !== "table"
              ? table.kind
              : table.approximateRows !== null
                ? `~${formatCount(table.approximateRows)}`
                : "",
          expandable: true,
          table,
          badges: [],
        });
        if (!open.has(tid)) continue;
        for (const column of table.columns) {
          const badges: string[] = [];
          if (column.primaryKeyPosition !== null) badges.push("key");
          if (column.restricted) badges.push("restricted");
          if (column.generated) badges.push("generated");
          out.push({
            id: `${tid}.c.${column.name}`,
            level: 3,
            kind: "column",
            label: column.name,
            detail: `${column.databaseType}${column.nullable ? "" : " · not null"}`,
            expandable: false,
            badges,
          });
        }
        for (const index of table.indexes) {
          out.push({
            id: `${tid}.i.${index.name}`,
            level: 3,
            kind: "index",
            label: index.name,
            detail: `(${index.columns.join(", ")})${index.unique ? " unique" : ""}`,
            expandable: false,
            badges: [],
          });
        }
        for (const fk of table.foreignKeys) {
          out.push({
            id: `${tid}.f.${fk.columns.join(",")}`,
            level: 3,
            kind: "fk",
            label: `${fk.columns.join(", ")} → ${fk.referencedTable}`,
            detail: `(${fk.referencedColumns.join(", ")})`,
            expandable: false,
            badges: [],
          });
        }
      }
    }
    return out;
  });

  $effect(() => {
    // Open the first schema once the catalog arrives.
    if (catalog && open.size === 0) {
      const first = catalog.tables[0]?.schema;
      if (first) open = new Set([`s:${first}`]);
    }
  });

  function toggle(id: string): void {
    const next = new Set(open);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    open = next;
  }

  function onKey(event: KeyboardEvent, node: Node, index: number): void {
    const move = (target: Node | undefined) => {
      if (!target) return;
      focused = target.id;
      queueMicrotask(() => document.getElementById(`node-${CSS.escape(target.id)}`)?.focus());
    };
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        move(nodes[index + 1]);
        break;
      case "ArrowUp":
        event.preventDefault();
        move(nodes[index - 1]);
        break;
      case "ArrowRight":
        event.preventDefault();
        if (node.expandable && !open.has(node.id)) toggle(node.id);
        else move(nodes[index + 1]?.level === node.level + 1 ? nodes[index + 1] : undefined);
        break;
      case "ArrowLeft":
        event.preventDefault();
        if (node.expandable && open.has(node.id)) toggle(node.id);
        else move([...nodes.slice(0, index)].reverse().find((n) => n.level === node.level - 1));
        break;
      case "Enter":
      case " ":
        event.preventDefault();
        activate(node);
        break;
    }
  }

  function activate(node: Node): void {
    if (node.kind === "table" && node.table && connection) {
      void app.queries.openSchema(connection.id, `${node.table.schema}.${node.table.name}`);
    } else if (node.expandable) {
      toggle(node.id);
    }
  }

  async function query(table: CatalogTable): Promise<void> {
    if (!connection) return;
    await app.queries.newQueryTab({
      connectionId: connection.id,
      sql: previewQuery(connection.dialect, table.schema, table.name),
      title: table.name,
    });
  }
</script>

<div class="explorer">
  {#if app.projectConnections.length === 0}
    <p class="empty">This project has no connections, so there is nothing to explore yet.</p>
    <button
      type="button"
      class="add-first"
      onclick={() => void commands.get("addConnection").run()}
    >
      Add a connection
    </button>
  {:else}
    <div class="which">
      <DropdownMenu.Root>
        <DropdownMenu.Trigger class="explorer-pick" aria-label="Connection to explore">
          <span class="pick-name">{connection?.name}</span>
          <ChevronDown size={14} aria-hidden="true" />
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content class="mirno-menu" align="start" sideOffset={4}>
            <DropdownMenu.RadioGroup
              value={connection?.id ?? ""}
              onValueChange={(id) => (ui.explorerConnectionId = id)}
            >
              {#each app.projectConnections as c (c.id)}
                <DropdownMenu.RadioItem class="mirno-menu-item" value={c.id}>
                  {#snippet children({ checked })}
                    <span class="pick-check">
                      {#if checked}<Check size={14} aria-hidden="true" />{/if}
                    </span>
                    {c.name}
                    <span class="pick-badge">
                      <TargetBadge
                        environment={c.environment}
                        permission={c.permission}
                        snapshotAt={c.snapshotAt ?? null}
                      />
                    </span>
                  {/snippet}
                </DropdownMenu.RadioItem>
              {/each}
            </DropdownMenu.RadioGroup>
            <DropdownMenu.Separator class="menu-sep" />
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
              <p class="pick-note">Sample connections come with Mirno and cannot be edited.</p>
            {/if}
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
      <IconButton
        icon={RefreshCw}
        label="Refresh the index for {connection?.name ?? 'this connection'}"
        disabled={!connection || cat?.status === "loading"}
        onclick={() => connection && void app.connections.loadCatalog(connection.id, true)}
      />
    </div>
    {#if connection}
      <div class="target">
        <TargetBadge
          environment={connection.environment}
          permission={connection.permission}
          snapshotAt={connection.snapshotAt ?? null}
        />
      </div>
    {/if}

    {#if cat?.status === "loading" && !catalog}
      <p class="empty" role="status">Reading the schema.</p>
    {:else if cat?.status === "error"}
      <StateNotice
        tone="review"
        title="The schema could not be read"
        body={cat.error?.message}
        live="status"
        compact
        actions={[
          {
            label: "Try again",
            onclick: () => connection && void app.connections.loadCatalog(connection.id, true),
          },
        ]}
      />
    {/if}

    {#if catalog}
      <p class="fresh">
        Indexed {relativeTime(catalog.indexedAt, app.now)}{cat?.status === "loading"
          ? " · refreshing"
          : ""}
      </p>
      <div role="tree" aria-label="Schema of {connection?.name}" class="tree">
        {#each nodes as node, index (node.id)}
          <div
            id="node-{node.id}"
            class={["node", focused === node.id && "selected"]}
            role="treeitem"
            aria-level={node.level}
            aria-selected={focused === node.id}
            aria-expanded={node.expandable ? open.has(node.id) : undefined}
            tabindex={focused === node.id || (focused === null && index === 0) ? 0 : -1}
            style:padding-left="{(node.level - 1) * 14 + 4}px"
            title={node.table?.comment ?? undefined}
            onfocus={() => (focused = node.id)}
            onkeydown={(e) => onKey(e, node, index)}
            onclick={() => {
              focused = node.id;
              activate(node);
            }}
            ondblclick={() =>
              node.table &&
              connection &&
              void app.queries.openSchema(connection.id, `${node.table.schema}.${node.table.name}`)}
          >
            <span class="twisty" aria-hidden="true">
              {#if node.expandable}{#if open.has(node.id)}<ChevronDown
                    size={14}
                  />{:else}<ChevronRight size={14} />{/if}{/if}
            </span>
            {#if node.kind === "table"}<TableProperties
                size={14}
                aria-hidden="true"
              />{:else if node.kind === "column" && node.badges.includes("key")}<Key
                size={14}
                aria-hidden="true"
              />{:else if node.kind === "fk"}<Link2 size={14} aria-hidden="true" />{/if}
            <span class="label">{node.label}</span>
            {#each node.badges as badge (badge)}<span class="badge">{badge}</span>{/each}
            <span class="detail">{node.detail}</span>
            {#if node.table}
              <button
                type="button"
                class="query"
                tabindex="-1"
                aria-label="New query on {node.table.name}"
                title="New query on {node.table.name}"
                onclick={(e) => {
                  e.stopPropagation();
                  void query(node.table as CatalogTable);
                }}
              >
                <SquarePen size={14} aria-hidden="true" />
              </button>
            {/if}
          </div>
        {/each}
      </div>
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
    min-height: 28px;
    min-width: 0;
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
  }
  .pick-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pick-check {
    display: inline-flex;
    width: 14px;
    color: var(--mirno-accent);
  }
  .pick-badge {
    margin-left: auto;
  }
  .target {
    padding: 4px 0;
  }
  .fresh {
    padding: 0 4px 8px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .empty {
    padding: 16px 8px;
    color: var(--mirno-muted);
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
    width: 14px;
    color: var(--mirno-muted);
  }
  .label {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .detail {
    margin-left: auto;
    padding-left: 8px;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .badge {
    padding: 0 4px;
    border: 1px solid var(--mirno-edge);
    border-radius: 3px;
    color: var(--mirno-muted);
    font-size: 11px;
    line-height: 14px;
  }
  .query {
    display: none;
    width: 24px;
    height: 24px;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
  }
  .node:hover .query,
  .node:focus-within .query {
    display: inline-flex;
  }
  .query:hover {
    color: var(--mirno-ink);
    background: var(--mirno-active);
  }
  .pick-note {
    padding: 4px 8px 6px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .add-first {
    margin: 0 var(--mirno-space-3);
    min-height: 28px;
    padding: 0 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-accent);
    font-weight: 600;
  }
  .add-first:hover {
    background: var(--mirno-hover);
  }
</style>
