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
    <h2>Pick a table or write SQL</h2>
    <p>New tabs start on {app.defaultConnection?.name ?? "the first connection"}.</p>
    <div class="actions">
      <button type="button" class="m-btn primary" onclick={() => void commands.get("newTab").run()}>
        New SQL tab
      </button>
      {#if app.tabs.tabs.length > 0}
        <button type="button" class="m-btn" onclick={() => app.tabs.show()}>
          Show open tabs · {app.tabs.tabs.length}
        </button>
      {/if}
    </div>
    <p class="agent">
      No agent is ready. Mirno uses the one you already have.
      <button
        type="button"
        class="m-btn quiet"
        onclick={() => void commands.get("openProviderSetup").run()}
      >
        Open provider setup
      </button>
    </p>
  {/if}
</div>

<style>
  .empty {
    max-width: 560px;
    padding: 32px 24px;
  }
  h2 {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
  }
  p {
    margin: 4px 0 12px;
    color: var(--mirno-muted);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .agent {
    margin-top: 32px;
  }
</style>
