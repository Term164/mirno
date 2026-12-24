<script lang="ts">
  import { inert } from "@mirno/views";
  import { oneLine } from "../lib/sql";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import RunControls from "./RunControls.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();
</script>

<!-- The SQL of a tab whose rows are the point. It always shows what gave the rows. -->
<div class="line">
  <div class="sql">
    <code title={inert(tab.sql)}>{inert(oneLine(tab.sql))}</code>
    <button type="button" class="m-btn quiet" onclick={() => tab.editSql()}>Edit SQL</button>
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
  code {
    min-width: 0;
    overflow: hidden;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
