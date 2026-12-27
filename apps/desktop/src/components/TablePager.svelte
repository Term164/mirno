<script lang="ts">
  import { ChevronLeft, ChevronRight } from "@lucide/svelte";
  import { hasStableOrder, type Pager, type TableLook, type TableTab } from "../lib/table-look";

  interface Props {
    shown: TableTab;
    pager: Pager;
    /** Other rows are on their way. */
    busy: boolean;
    onLook: (look: TableLook) => void;
  }

  let { shown, pager, busy, onLook }: Props = $props();

  /** A button that is not of use now keeps the focus, for whoever pages with the keyboard. */
  const go = (look: TableLook | null) => () => {
    if (look && !busy) onLook(look);
  };
</script>

<div class="pager" role="group" aria-label="Rows of the table" aria-busy={busy}>
  <p role="status">
    {pager.text}
    {#if !hasStableOrder(shown.table) && (pager.previous || pager.next)}
      <span class="note">Without a key, pages can share rows or miss some.</span>
    {/if}
  </p>
  {#if pager.all}
    <button type="button" class="m-btn quiet small" onclick={go(pager.all)}>Show all</button>
  {/if}
  {#if pager.previous || pager.next}
    <button
      type="button"
      class="m-btn small"
      aria-disabled={!pager.previous}
      onclick={go(pager.previous)}
    >
      <ChevronLeft size={14} aria-hidden="true" /> Previous
    </button>
    <button type="button" class="m-btn small" aria-disabled={!pager.next} onclick={go(pager.next)}>
      Next <ChevronRight size={14} aria-hidden="true" />
    </button>
  {/if}
</div>

<style>
  .pager {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 4px 8px;
    margin: 0 8px;
    padding: 4px 8px 4px 12px;
    border-top: 1px solid var(--mirno-rule);
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  p {
    margin: 0 auto 0 0;
  }
  .note {
    margin-left: 8px;
  }
  .m-btn[aria-disabled="true"] {
    opacity: 0.5;
    cursor: not-allowed;
  }
</style>
