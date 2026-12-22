<script lang="ts">
  import { TriangleAlert } from "@lucide/svelte";
  import type { ResultView } from "@mirno/contracts";
  import { formatCount, formatDuration, nextIndex } from "@mirno/views";
  import type { QueryTab } from "../lib/state/tabs.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const result = $derived(tab.activeResult);
  const truncation = $derived(result?.summary?.truncated ?? null);

  const views: { id: ResultView; label: string }[] = [
    { id: "table", label: "Table" },
    { id: "chart", label: "Chart" },
    { id: "explain", label: "Explain" },
  ];

  function onTabKey(event: KeyboardEvent, index: number): void {
    const next = nextIndex(index, event.key, {
      count: views.length,
      axis: "horizontal",
      wrap: true,
    });
    if (next === null) return;
    event.preventDefault();
    const target = views[next];
    if (target) {
      tab.chooseView(target.id);
      queueMicrotask(() => document.getElementById(`view-${tab.id}-${target.id}`)?.focus());
    }
  }

  const rowsText = $derived.by(() => {
    const summary = result?.summary;
    if (result?.status === "running") return `${formatCount(result.rows.loadedCount)} rows so far`;
    if (!summary) return null;
    return `${formatCount(summary.rows)} ${summary.rows === 1 ? "row" : "rows"}`;
  });
</script>

<div class="head">
  <div class="views" role="tablist" aria-label="Result view">
    {#each views as view, index (view.id)}
      <button
        id="view-{tab.id}-{view.id}"
        type="button"
        role="tab"
        class="vtab"
        aria-selected={tab.view === view.id}
        aria-controls="view-panel-{tab.id}"
        tabindex={tab.view === view.id ? 0 : -1}
        onclick={() => tab.chooseView(view.id)}
        onkeydown={(e) => onTabKey(e, index)}
      >
        {view.label}
      </button>
    {/each}
  </div>
  <p class="figures">
    {#if rowsText}<span>{rowsText}</span>{/if}
    {#if result?.summary}<span aria-hidden="true">·</span><span>
        {formatDuration(result.summary.elapsedMs)}
      </span>{/if}
    {#if truncation}
      <span class="trunc"><TriangleAlert size={14} aria-hidden="true" /> Truncated</span>
    {/if}
  </p>
</div>

<style>
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex: none;
    padding: 0 20px;
    min-height: 40px;
  }
  .views {
    display: flex;
    gap: 16px;
  }
  .vtab {
    min-height: 40px;
    padding: 0;
    border: 0;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-chat);
    font-weight: 500;
  }
  .vtab:hover {
    color: var(--mirno-ink);
  }
  .vtab[aria-selected="true"] {
    color: var(--mirno-accent);
    border-bottom-color: var(--mirno-accent);
    font-weight: 600;
  }
  .figures {
    display: flex;
    align-items: center;
    gap: 8px;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    color: var(--mirno-muted);
  }
  .trunc {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0 6px;
    border: 1px solid var(--mirno-review);
    border-radius: var(--mirno-radius-control);
    color: var(--mirno-review);
    font-family: var(--mirno-font-sans);
    font-weight: 700;
  }
</style>
