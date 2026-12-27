<script lang="ts">
  import { Play, Square } from "@lucide/svelte";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { runLabel, type QueryTab } from "../lib/state/tabs.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const app = useApp();
  const commands = useCommands();
  const runStatement = $derived(commands.get("runStatement"));
  const cancelQuery = $derived(commands.get("cancelQuery"));
  const proposeChange = $derived(commands.get("proposeChange"));

  const connection = $derived(app.connection(tab.connectionId));
  const runName = $derived(connection ? runLabel(connection) : "Run");
  const blocked = $derived(app.runner.blockReason(tab));
  const runDisabled = $derived(blocked !== null);
</script>

<div class="run-controls">
  {#if runDisabled && !tab.busy && blocked}
    <span class="reason" id="run-reason-{tab.id}">{blocked}</span>
    {#if connection && (connection.status.kind === "disconnected" || connection.status.kind === "failed")}
      <button
        type="button"
        class="m-btn quiet"
        onclick={() => void app.connections.connect(connection.id)}
      >
        Reconnect
      </button>
    {/if}
  {/if}
  {#if tab.writeAtCaret}
    <button
      type="button"
      class="m-btn"
      disabled={proposeChange.disabled !== undefined}
      onclick={() => void proposeChange.run()}
      title="Shows which rows would change. Nothing is saved until you approve it."
    >
      Review change
    </button>
  {/if}
  {#if tab.busy}
    <button
      type="button"
      class="m-btn run"
      onclick={() => void cancelQuery.run()}
      aria-label="Stop the running query. {cancelQuery.shortcutLabel}"
    >
      <Square size={14} aria-hidden="true" /> Stop
    </button>
  {:else}
    <button
      type="button"
      class="m-btn primary run"
      disabled={runDisabled}
      aria-describedby={runDisabled ? `run-reason-${tab.id}` : undefined}
      title="{runName}. {runStatement.shortcutLabel} runs the selection or the statement under the cursor"
      onclick={() => void runStatement.run()}
    >
      <Play size={14} aria-hidden="true" />
      <span class="run-name">{runName}</span>
    </button>
  {/if}
</div>

<style>
  .run-controls {
    display: flex;
    flex: 1 1 auto;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    min-width: 0;
  }
  .run {
    min-height: 32px;
    max-width: 100%;
    padding-inline: var(--mirno-space-4);
  }
  .run-name {
    max-width: 32ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .reason {
    color: var(--mirno-review);
    font-weight: 600;
    font-size: var(--mirno-text-meta);
  }
</style>
