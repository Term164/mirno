<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { completionSchema } from "../lib/sql";
  import { tableOfStatement } from "../lib/preview-tab";
  import { prefs } from "../lib/prefs.svelte";
  import { EDITOR_MIN_PX, RESULTS_MIN_PX, SPLIT_RANGE } from "../lib/layout";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import ParamsPanel from "./ParamsPanel.svelte";
  import QueryToolbar from "./QueryToolbar.svelte";
  import ResultsPane from "./ResultsPane.svelte";
  import RowSplitter from "./RowSplitter.svelte";
  import SqlEditor from "./SqlEditor.svelte";
  import SqlLine from "./SqlLine.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const app = useApp();
  const commands = useCommands();
  let host = $state<HTMLDivElement>();

  const connection = $derived(app.connection(tab.connectionId));
  const editorDialect = $derived(connection?.dialect ?? tab.removed?.dialect ?? null);
  const catalog = $derived(app.connections.catalogs.get(tab.connectionId)?.catalog ?? null);
  // Names are completed from it, and it tells the rows of a table from other results.
  $effect(() => {
    if (connection?.status.kind === "connected" && !app.connections.catalogs.has(connection.id))
      void app.connections.loadCatalog(connection.id);
  });
  const completion = $derived(completionSchema(catalog?.tables ?? []));
  const params = $derived(tab.statementParams);
  const split = $derived(prefs.layout.editorSplit);
  /** A table that is still being read for the first time has no version yet. */
  const folded = $derived(tab.folded && (tab.canFold || tab.versions.length === 0) && !tab.removed);
</script>

{#snippet parameters()}
  {#if params.length > 0}
    <ParamsPanel
      {params}
      missingPrompt={tab.missingBindings}
      onChange={(index, param) => tab.setParam(index, param)}
    />
  {/if}
{/snippet}

<div class="work" bind:this={host}>
  {#if folded}
    <section aria-label="SQL">
      <SqlLine {tab} />
      <!-- The filter of a table is typed above its rows. -->
      {#if !tableOfStatement(app, tab, tab)}{@render parameters()}{/if}
    </section>
  {:else}
    <section
      class="editor-pane"
      style:flex-basis="{split * 100}%"
      style:--editor-min="{EDITOR_MIN_PX}px"
      aria-label="SQL"
    >
      {#if tab.removed}
        <div class="banner">
          <StateNotice
            tone="review"
            compact
            title="{tab.removed.name} was removed."
            body="The SQL stays here to read or copy. Nothing can run on it. Use Copy to another connection to run it elsewhere."
            live="status"
          />
        </div>
      {/if}
      {#if tab.isCopy}
        <div class="banner">
          <StateNotice
            tone="info"
            compact
            title="Copied from {app.connection(tab.artifact.copiedFrom)?.name ??
              'another connection'}. This copy has not been run."
            body="Nothing has executed on {connection?.name ??
              'this connection'}. Check the SQL, then press Run."
            live="status"
          />
        </div>
      {/if}
      <div class="cm">
        {#if editorDialect}
          <SqlEditor
            value={tab.sql}
            dialect={editorDialect}
            schema={completion.schema}
            defaultSchema={completion.defaultSchema}
            label="SQL for {tab.title} on {connection?.name ??
              tab.removed?.name ??
              'a removed connection'}"
            focus={tab.focus}
            keys={commands.editorKeys}
            running={tab.busy}
            onChange={(text) => tab.setSql(text)}
            onSelection={(from, to, head) => {
              tab.selectionFrom = from;
              tab.selectionTo = to;
              tab.cursor = head;
            }}
          />
        {/if}
      </div>

      {@render parameters()}

      <QueryToolbar {tab} />
    </section>

    <RowSplitter
      {host}
      label="Resize editor and results"
      value={split}
      min={SPLIT_RANGE.min}
      max={SPLIT_RANGE.max}
      onChange={(next) => prefs.setLayout({ ...prefs.layout, editorSplit: next })}
    />
  {/if}

  <section class="results" style:min-height="{RESULTS_MIN_PX}px" aria-label="Results">
    <ResultsPane {tab} />
  </section>
</div>

<style>
  .work {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    overflow: hidden auto;
  }
  /* The pane is never shorter than its parts: banner, editor at its minimum, parameters and the bar.
     That is the automatic minimum of a flex item. WebKit does not apply min-content here. */
  .editor-pane {
    display: flex;
    flex-direction: column;
    flex: none;
  }
  .banner {
    padding: 8px 12px 0;
  }
  .cm {
    flex: 1;
    margin-top: 8px;
    contain: size;
    min-height: var(--editor-min);
  }
  /* A short or zoomed window scrolls the whole work area, so some rows always show. */
  .results {
    flex: 1;
    display: flex;
    flex-direction: column;
  }
</style>
