<script lang="ts">
  import { unknownKind } from "@mirno/contracts";
  import { dialectLabel, environmentLabel, formatCount, formatDuration } from "@mirno/views";
  import { useApp } from "../context";
  import { statusBarConnection } from "../lib/status";

  const app = useApp();
  const tab = $derived(app.tabs.activeQuery);
  const connectionId = $derived.by(() => {
    const active = app.tabs.active;
    if (!active) return null;
    if (active.kind === "proposal")
      return (
        app.proposals.list.find((p) => p.id === active.proposalId)?.target.connectionId ?? null
      );
    return active.connectionId;
  });
  const connection = $derived(app.connection(connectionId) ?? app.defaultConnection);
  const result = $derived(tab?.activeResult ?? null);
  const elapsed = $derived.by(() => {
    if (!result) return null;
    if (result.status === "running") {
      void app.now;
      return formatDuration(Math.max(0, performance.now() - result.startedAtMs));
    }
    return null;
  });

  const shown = $derived(statusBarConnection(app.link, connection?.status.kind ?? null));

  const queryText = $derived.by(() => {
    if (!result) return null;
    switch (result.status) {
      case "running":
        return `Running · ${formatCount(result.rows.loadedCount)} rows fetched`;
      case "loading":
        return `Loading rows · ${formatCount(result.rows.loadedCount)} of ${formatCount(result.rows.rowCount)}`;
      case "ready":
        // The results pane already gives the row count and the time of a finished result.
        return result.summary?.truncated ? "Truncated" : null;
      case "cancelled":
        return result.cancelConfirmed ? "Cancelled" : "Cancel requested, not confirmed";
      case "failed":
        return "Failed";
      case "expired":
        return "Expired";
      default:
        return unknownKind(result.status, null, "result status");
    }
  });
</script>

<footer class="status" aria-label="Status">
  {#if connection}
    <span class="item">{dialectLabel(connection.dialect)} · {connection.database}</span>
    <span class="sep" aria-hidden="true">/</span>
    <span class="item">{environmentLabel(connection.environment)}</span>
    <span class="sep" aria-hidden="true">/</span>
  {/if}
  <span class={["item", shown.warn && "warn"]} data-state={connection?.status.kind}>
    {shown.text}
  </span>
  <span class="spacer"></span>
  {#if queryText}<span class="item">{queryText}</span>{/if}
  {#if elapsed}<span class="sep" aria-hidden="true">/</span><span class="item">{elapsed}</span>{/if}
</footer>

<style>
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 100%;
    padding: 0 12px;
    border-top: 1px solid var(--mirno-rule);
    background: var(--mirno-rail);
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    white-space: nowrap;
    overflow: hidden;
  }
  .spacer {
    flex: 1;
  }
  .sep {
    opacity: 0.7;
  }
  .warn {
    color: var(--mirno-review);
    font-weight: 600;
  }
  [data-state="disconnected"],
  [data-state="failed"] {
    color: var(--mirno-review);
    font-weight: 600;
  }
</style>
