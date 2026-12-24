<script lang="ts">
  import { ChevronRight } from "@lucide/svelte";
  import type { Catalog, CatalogTable, Connection } from "@mirno/contracts";
  import { formatCount, inert } from "@mirno/views";
  import { useApp } from "../context";
  import { RELATION_LABELS, incoming, isView, referencedTable } from "../lib/explorer/relations";
  import { tableId } from "../lib/explorer/tree";
  import { openPreview } from "../lib/preview-tab";
  import { tableKey } from "../lib/sql";
  import type { Ask } from "../lib/state/ask.svelte";
  import { TABLE_IDEAS } from "../lib/ask-about";
  import { canBeAsked } from "../lib/rules/provider";
  import AgentAnswer from "./AgentAnswer.svelte";
  import AgentAsk from "./AgentAsk.svelte";
  import DefinitionText from "./DefinitionText.svelte";

  interface Props {
    table: CatalogTable;
    catalog: Catalog;
    connection: Connection;
    /** What was asked about this table. */
    ask: Ask;
    /** Shows another entry of the index. */
    onSelect: (id: string) => void;
  }

  let { table, catalog, connection, ask, onSelect }: Props = $props();
  const app = useApp();

  const pointing = $derived(incoming(catalog.tables, table));
  const connected = $derived(pointing.length > 0 || table.foreignKeys.length > 0);
  /** The place of a column in the key matters only when the key has several. */
  const keyColumns = $derived(
    table.columns.filter((column) => column.primaryKeyPosition !== null).length,
  );
  let openTrigger = $state<string | null>(null);
</script>

{#snippet link(other: CatalogTable)}
  <button type="button" class="link" onclick={() => onSelect(tableId(other))}>
    {inert(other.schema === table.schema ? other.name : tableKey(other))}
  </button>
{/snippet}

<header>
  <h2>{inert(table.name)}</h2>
  <p class="meta">
    {RELATION_LABELS[table.kind]} in {inert(table.schema)}{table.approximateRows !== null
      ? ` · about ${formatCount(table.approximateRows)} rows`
      : ""}
  </p>
  {#if table.comment}
    <p class="meta" title="Comment stored in the database. Shown as text only.">
      {inert(table.comment)}
    </p>
  {/if}
  <div class="actions">
    <button
      type="button"
      class="m-btn small"
      onclick={() => void openPreview(app, connection, table)}
    >
      Show rows
    </button>
    {#if connected}
      <button
        type="button"
        class="m-btn small"
        onclick={() => app.queries.openMap(connection.id, [table])}
      >
        Show on the map
      </button>
    {/if}
  </div>
</header>

{#if canBeAsked(app.providers.selected)}
  <div class="agent">
    <AgentAnswer {ask} label="About {inert(table.name)}" doing="is reading the definitions" />
    <AgentAsk
      {ask}
      title="Ask about this table"
      quiet
      ideas={TABLE_IDEAS}
      field={{ label: "Ask about this table", placeholder: "Ask about this table" }}
      goesAlong="The name of the table goes along."
      question={(text) => ({
        connectionId: connection.id,
        text,
        about: { kind: "table", table: { schema: table.schema, name: table.name } },
      })}
    />
  </div>
{/if}

<table>
  <caption>Columns</caption>
  <thead>
    <tr>
      <th scope="col">Name</th>
      <th scope="col">Type</th>
      <th scope="col">Null</th>
      <th scope="col">Key</th>
      <th scope="col">Notes</th>
    </tr>
  </thead>
  <tbody>
    {#each table.columns as column (column.name)}
      <tr>
        <th scope="row">{inert(column.name)}</th>
        <td class="mono">{inert(column.databaseType)}</td>
        <td>{column.nullable ? "yes" : "no"}</td>
        <td>
          {#if column.primaryKeyPosition !== null}
            primary{keyColumns > 1 ? ` ${column.primaryKeyPosition}` : ""}
          {/if}
        </td>
        <td>
          {#if column.restricted}<strong>Restricted: hidden from agents and programs.</strong>
          {/if}
          {#if column.generated}Generated.
          {/if}
          {inert(column.comment ?? "")}
        </td>
      </tr>
    {/each}
  </tbody>
</table>

{#if table.indexes.length > 0}
  <h3>Indexes</h3>
  <ul>
    {#each table.indexes as index (index.name)}
      <li>
        <span class="mono">{inert(index.name)}</span> on {inert(
          index.columns.join(", "),
        )}{index.unique ? " · unique" : ""}
      </li>
    {/each}
  </ul>
{/if}

{#if table.foreignKeys.length > 0}
  <h3>Points at</h3>
  <ul>
    {#each table.foreignKeys as key, at (at)}
      {const other = $derived(referencedTable(catalog.tables, table, key))}
      <li>
        <span class="mono">{inert(key.columns.join(", "))}</span> →
        {#if other}{@render link(other)}{:else}{inert(key.referencedTable)}{/if}
        <span class="mono">{inert(key.referencedColumns.join(", "))}</span>
      </li>
    {/each}
  </ul>
{/if}

{#if pointing.length > 0}
  <h3>Referenced by</h3>
  <ul>
    {#each pointing as { from, key }, at (at)}
      <li>
        {@render link(from)}
        <span class="mono">{inert(key.columns.join(", "))}</span> →
        <span class="mono">{inert(key.referencedColumns.join(", "))}</span>
      </li>
    {/each}
  </ul>
{/if}

{#if table.checks.length > 0}
  <h3>Check rules</h3>
  <ul>
    {#each table.checks as check, at (at)}
      <li>
        {#if check.name}<span class="mono">{inert(check.name)}</span>:
        {/if}
        <span class="mono">{inert(check.condition)}</span>
      </li>
    {/each}
  </ul>
{/if}

{#if table.triggers.length > 0}
  <h3>Triggers</h3>
  <ul>
    {#each table.triggers as trigger (trigger)}
      {const open = $derived(openTrigger === trigger)}
      <li>
        <button
          type="button"
          class="disclose mono"
          aria-expanded={open}
          onclick={() => (openTrigger = open ? null : trigger)}
        >
          <ChevronRight size={14} class={open ? "open" : ""} aria-hidden="true" />
          {inert(trigger)}
        </button>
        {#if open}
          <DefinitionText
            {connection}
            object={{ kind: "trigger", schema: table.schema, table: table.name, name: trigger }}
            label="Code of {inert(trigger)}"
          />
        {/if}
      </li>
    {/each}
  </ul>
{/if}

{#if isView(table)}
  <h3>Code</h3>
  <DefinitionText
    {connection}
    object={{ kind: "view", schema: table.schema, name: table.name }}
    label="Code of {inert(table.name)}"
  />
{/if}

<style>
  .agent {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    margin: 12px 0 8px;
  }
  h2 {
    margin: 0;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    overflow-wrap: anywhere;
  }
  h3 {
    margin: 24px 0 4px;
    font-size: var(--mirno-text-ui);
    font-weight: 600;
  }
  .meta {
    margin: 2px 0 0;
    color: var(--mirno-muted);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 12px;
  }
  table {
    width: 100%;
    margin-top: 24px;
    border-collapse: collapse;
  }
  caption {
    padding-bottom: 4px;
    font-weight: 600;
    text-align: left;
  }
  th,
  td {
    padding: 6px 12px 6px 0;
    text-align: left;
    border-bottom: 1px solid var(--mirno-rule);
    vertical-align: top;
  }
  tbody th {
    font-weight: 500;
  }
  thead th {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    padding: 3px 0;
    overflow-wrap: anywhere;
  }
  .mono {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
  .link,
  .disclose {
    min-height: var(--mirno-hit);
    padding: 0;
    border: 0;
    background: none;
  }
  .link {
    color: var(--mirno-accent);
    font-weight: 600;
  }
  .link:hover {
    text-decoration: underline;
  }
  .disclose {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--mirno-ink);
  }
  .disclose :global(.open) {
    transform: rotate(90deg);
  }
</style>
