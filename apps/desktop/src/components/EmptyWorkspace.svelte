<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { canBeAsked } from "../lib/rules/provider";
  import AgentSetup from "./AgentSetup.svelte";

  const app = useApp();
  const ui = useUi();
  const commands = useCommands();
  const agent = $derived(canBeAsked(app.providers.selected));
  const noConnections = $derived(app.projectConnections.length === 0);
</script>

<div class="scroll">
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
      {#if !agent}<p class="next">Next, Mirno helps you set up an agent.</p>{/if}
    {:else}
      <!-- With an agent to ask, the conversation stands here instead. -->
      <h2>Set up an agent</h2>
      <p>
        You ask in your own words, and the agent finds the answer in your data. Mirno uses an agent
        on this computer with your own account. One is enough.
      </p>
      <AgentSetup level={3} onReady={() => ui.composerFocus.request()} />
      <h2 class="or">Or start without one</h2>
      <p>
        Pick a table in the Explorer, or write SQL. New tabs start on {app.defaultConnection
          ?.name ?? "the first connection"}.
      </p>
      <div class="actions">
        <button type="button" class="m-btn" onclick={() => void commands.get("newTab").run()}>
          New SQL tab
        </button>
        {#if app.tabs.tabs.length > 0}
          <button type="button" class="m-btn" onclick={() => app.tabs.show()}>
            Show open tabs · {app.tabs.tabs.length}
          </button>
        {/if}
      </div>
    {/if}
  </div>
</div>

<style>
  .scroll {
    height: 100%;
    overflow: auto;
  }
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
  .or {
    margin-top: 32px;
  }
  .next {
    margin: 12px;
  }
</style>
