<script lang="ts">
  import { RefreshCw } from "@lucide/svelte";
  import { StateNotice, formatCount } from "@mirno/views";
  import { useApp } from "../context";
  import { relativeTime } from "../lib/dates";
  import { previewQuery } from "../lib/sql";
  import type { SchemaTab } from "../lib/state/tabs.svelte";

  interface Props {
    tab: SchemaTab;
  }

  let { tab }: Props = $props();
  const app = useApp();

  const connection = $derived(app.connection(tab.connectionId));
  const cat = $derived(app.connections.catalogs.get(tab.connectionId));
  const catalog = $derived(cat?.catalog ?? null);
  const selected = $derived(
    catalog?.tables.find((t) => `${t.schema}.${t.name}` === tab.selectedTable) ??
      catalog?.tables[0] ??
      null,
  );

  $effect(() => {
    if (!app.connections.catalogs.has(tab.connectionId))
      void app.connections.loadCatalog(tab.connectionId);
  });
</script>

<div class="schema">
  <aside class="list" aria-label="Tables">
    {#if catalog}
      <ul>
        {#each catalog.tables as table (`${table.schema}.${table.name}`)}
          <li>
            <button
              type="button"
              aria-current={selected === table ? "true" : undefined}
              class={selected === table ? "active" : undefined}
              onclick={() => (tab.selectedTable = `${table.schema}.${table.name}`)}
            >
              {table.schema}.{table.name}
              <span class="kind">{table.kind}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </aside>

  <section class="detail" aria-label="Table definition">
    {#if cat?.status === "loading" && !catalog}
      <p role="status">Reading the schema.</p>
    {:else if cat?.status === "error"}
      <StateNotice
        tone="review"
        title="The schema could not be read"
        body={cat.error?.message}
        live="status"
        actions={[
          {
            label: "Try again",
            onclick: () => void app.connections.loadCatalog(tab.connectionId, true),
          },
        ]}
      />
    {:else if !catalog || !selected}
      <StateNotice
        tone="neutral"
        title="No tables"
        body="This connection has no tables the app may show."
      />
    {:else}
      <header>
        <h2>{selected.schema}.{selected.name}</h2>
        <p class="meta">
          {selected.kind}{selected.approximateRows !== null
            ? ` · about ${formatCount(selected.approximateRows)} rows`
            : ""} · indexed {relativeTime(catalog.indexedAt, app.now)}
          <button
            type="button"
            class="link"
            onclick={() => void app.connections.loadCatalog(tab.connectionId, true)}
          >
            <RefreshCw size={12} aria-hidden="true" /> Refresh
          </button>
        </p>
        {#if selected.comment}<p
            class="comment"
            title="Comment stored in the database. Shown as text only."
          >
            {selected.comment}
          </p>{/if}
        {#if connection}
          <button
            type="button"
            class="open"
            onclick={() =>
              void app.queries.newQueryTab({
                connectionId: connection.id,
                sql: previewQuery(connection.dialect, selected.schema, selected.name),
                title: selected.name,
              })}
          >
            New query on {selected.name}
          </button>
        {/if}
      </header>

      <table>
        <caption>Columns</caption>
        <thead>
          <tr>
            <th scope="col">Name</th><th scope="col">Type</th><th scope="col">Null</th><th
              scope="col"
            >
              Key
            </th><th scope="col">Notes</th>
          </tr>
        </thead>
        <tbody>
          {#each selected.columns as column (column.name)}
            <tr>
              <th scope="row">{column.name}</th>
              <td class="mono">{column.databaseType}</td>
              <td>{column.nullable ? "yes" : "no"}</td>
              <td>
                {column.primaryKeyPosition !== null ? `primary ${column.primaryKeyPosition}` : ""}
              </td>
              <td>
                {#if column.restricted}<strong>Restricted: values are masked.</strong>
                {/if}
                {#if column.generated}Generated.
                {/if}
                {column.comment ?? ""}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>

      {#if selected.indexes.length > 0}
        <h3>Indexes</h3>
        <ul class="plain">
          {#each selected.indexes as index (index.name)}
            <li>
              <span class="mono">{index.name}</span> ({index.columns.join(", ")}){index.unique
                ? " · unique"
                : ""}
            </li>
          {/each}
        </ul>
      {/if}
      {#if selected.foreignKeys.length > 0}
        <h3>Foreign keys</h3>
        <ul class="plain">
          {#each selected.foreignKeys as fk (fk.columns.join(","))}
            <li>
              <span class="mono">{fk.columns.join(", ")}</span> → {fk.referencedTable} ({fk.referencedColumns.join(
                ", ",
              )})
            </li>
          {/each}
        </ul>
      {/if}
      {#if selected.triggers.length > 0}
        <h3>Triggers</h3>
        <ul class="plain">
          {#each selected.triggers as t (t)}<li class="mono">{t}</li>{/each}
        </ul>
      {/if}
    {/if}
  </section>
</div>

<style>
  .schema {
    display: flex;
    height: 100%;
    min-height: 0;
  }
  .list {
    width: 220px;
    flex: none;
    overflow: auto;
    padding: 8px;
    border-right: 1px solid var(--mirno-rule);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .list button {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    min-height: 28px;
    align-items: center;
    padding: 0 8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    text-align: left;
  }
  .list button:hover {
    background: var(--mirno-hover);
  }
  .list button.active {
    background: var(--mirno-selected);
    font-weight: 600;
  }
  .kind {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .detail {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 16px 20px;
  }
  h2 {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
  }
  h3 {
    margin-top: 16px;
    font-size: var(--mirno-text-chat);
  }
  .meta,
  .comment {
    color: var(--mirno-muted);
  }
  .link,
  .open {
    min-height: 24px;
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    margin-left: 8px;
  }
  .open {
    margin: 8px 0 0;
  }
  table {
    width: 100%;
    margin-top: 12px;
    border-collapse: collapse;
  }
  caption {
    text-align: left;
    font-weight: 600;
    padding-bottom: 4px;
  }
  th,
  td {
    padding: 4px 8px;
    text-align: left;
    border-bottom: 1px solid var(--mirno-rule);
    vertical-align: top;
  }
  thead th {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    background: var(--mirno-header-fill);
  }
  .mono {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
  .plain li {
    padding: 2px 0;
  }
</style>
