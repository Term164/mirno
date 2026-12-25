<script lang="ts">
  import { TriangleAlert } from "@lucide/svelte";
  import type { ResultView } from "@mirno/contracts";
  import { formatCount, formatDuration, formatUtc, roving } from "@mirno/views";
  import { useApp } from "../context";
  import { canDescribeChange } from "../lib/ask-about";
  import { dateGroup } from "../lib/dates";
  import { newRowColumns } from "../lib/state/new-row.svelte";
  import { canBeAsked } from "../lib/rules/provider";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import ResultDetails from "./ResultDetails.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const app = useApp();

  const result = $derived(tab.shownResult);
  const describes = $derived(
    canDescribeChange(tab, app.connection(tab.connectionId), canBeAsked(app.providers.selected)),
  );
  const addsRows = $derived(newRowColumns(tab, app.connection(tab.connectionId)) !== null);

  /** One of the two at a time. A row that was begun is kept for when the person comes back. */
  function toggle(part: "row" | "change"): void {
    const [row, change] = [tab.newRow.open, tab.asks.describingChange];
    tab.newRow.open = part === "row" && !row;
    tab.asks.describingChange = part === "change" && !change;
  }

  const truncation = $derived(result?.summary?.truncated ?? null);

  const views: { id: ResultView; label: string }[] = [
    { id: "table", label: "Table" },
    { id: "chart", label: "Chart" },
    { id: "explain", label: "Explain" },
  ];

  const rowsText = $derived.by(() => {
    const summary = result?.summary;
    if (result?.status === "running") return `${formatCount(result.rows.loadedCount)} rows so far`;
    if (!summary) return null;
    return `${formatCount(summary.rows)} ${summary.rows === 1 ? "row" : "rows"}`;
  });

  /** Said only when the rows are not from today. */
  const ranEarlier = $derived.by(() => {
    const at = result?.summary?.executedAt;
    return at && dateGroup(at, app.clock.now) !== "Today" ? formatUtc(at) : null;
  });
</script>

<div class="head">
  <div
    class="views"
    role="tablist"
    aria-label="Result view"
    {@attach roving({
      orientation: "horizontal",
      wrap: true,
      onMove: (index) => {
        const target = views[index];
        if (target) tab.chooseView(target.id);
      },
    })}
  >
    {#each views as view (view.id)}
      <button
        id="view-{tab.id}-{view.id}"
        type="button"
        role="tab"
        class="vtab"
        aria-selected={tab.view === view.id}
        aria-controls="view-panel-{tab.id}"
        tabindex={tab.view === view.id ? 0 : -1}
        onclick={() => tab.chooseView(view.id)}
      >
        {view.label}
      </button>
    {/each}
  </div>
  <div class="figures">
    {#if rowsText}<span>{rowsText}</span>{/if}
    {#if result?.summary}<span aria-hidden="true">·</span><span>
        {formatDuration(result.summary.elapsedMs)}
      </span>{/if}
    {#if truncation}
      <span class="trunc"><TriangleAlert size={14} aria-hidden="true" /> Truncated</span>
    {/if}
    {#if ranEarlier}<span aria-hidden="true">·</span><span>{ranEarlier}</span>{/if}
    <ResultDetails {tab} />
    {#if addsRows}
      <button
        type="button"
        class="m-btn small"
        aria-expanded={tab.newRow.open}
        onclick={() => toggle("row")}
      >
        Add row
      </button>
    {/if}
    {#if describes}
      <button
        type="button"
        class="m-btn small"
        aria-expanded={tab.asks.describingChange}
        onclick={() => toggle("change")}
      >
        Describe a change
      </button>
    {/if}
  </div>
</div>

<style>
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0 16px;
    flex: none;
    padding: 0 12px 0 20px;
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
    color: var(--mirno-ink);
    border-bottom-color: var(--mirno-muted);
    font-weight: 600;
  }
  .figures {
    display: flex;
    flex-wrap: wrap;
    margin-left: auto;
    align-items: center;
    gap: 8px;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    color: var(--mirno-muted);
  }
  .figures :global(.m-btn) {
    font-family: var(--mirno-font-sans);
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
