<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";

  const app = useApp();
  const commands = useCommands();
  const noConnections = $derived(app.projectConnections.length === 0);
</script>

<div class="empty">
  {#if noConnections}
    <StateNotice
      tone="neutral"
      title="{app.project?.name ?? 'This project'} has no connections yet"
      body="A project needs a database to work on. Manual SQL and the agent both start from a connection."
      actions={[
        { label: "Add connection", onclick: () => void commands.get("addConnection").run() },
      ]}
    />
  {:else}
    <StateNotice
      tone="neutral"
      title="No tab is open"
      body="Pick a table in Explorer, write a query, or ask the agent. New tabs start on {app
        .defaultConnection?.name ?? 'the first connection'}."
      actions={[
        { label: "New SQL tab", onclick: () => void commands.get("newTab").run() },
        {
          label: commands.get("askAgent").label,
          onclick: () => void commands.get("askAgent").run(),
        },
      ]}
    />
  {/if}
</div>

<style>
  .empty {
    max-width: 560px;
    padding: 32px 24px;
  }
</style>
