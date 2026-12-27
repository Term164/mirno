<script lang="ts">
  import { SqlLineText, inert } from "@mirno/views";
  import { useApp } from "../context";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import RunControls from "./RunControls.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();
  const app = useApp();
  const dialect = $derived(app.connection(tab.connectionId)?.dialect ?? null);
</script>

<!-- The SQL of a tab whose rows are the point. It always shows what gave the rows. -->
<div class="line">
  <div class="sql">
    <span class="text" title={inert(tab.sql)}><SqlLineText sql={tab.sql} {dialect} /></span>
    <button type="button" class="m-btn quiet" onclick={() => tab.sqlView.open()}>Edit SQL</button>
  </div>
  <RunControls {tab} />
</div>

<style>
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    padding: 8px 12px 8px 20px;
    border-bottom: 1px solid var(--mirno-rule);
  }
  .sql {
    display: flex;
    flex: 1 1 24ch;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .sql .m-btn {
    flex: none;
  }
  .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
