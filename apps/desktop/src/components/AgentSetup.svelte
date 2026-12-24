<script lang="ts">
  import { useApp, useUi } from "../context";
  import { announcer } from "../lib/announce.svelte";
  import { prefs } from "../lib/prefs.svelte";
  import { canBeAsked, providerStatusText } from "../lib/rules/provider";
  import AgentStep from "./AgentStep.svelte";

  /**
   * How to get an agent, while none can be asked. Mirno shows the commands and runs none of them.
   * A person runs them in a terminal, so it looks again when they come back to the window.
   */
  const app = useApp();
  const ui = useUi();
  const checking = $derived(app.providers.refreshing);

  async function check(): Promise<void> {
    if (checking) return;
    await app.providers.refresh();
    const { selected } = app.providers;
    if (!selected || !canBeAsked(selected)) return;
    announcer.say(`${selected.name}: ${providerStatusText(selected.status)}.`);
    ui.composerFocus.request();
  }

  function use(id: string): void {
    prefs.setProvider(id, null);
    ui.composerFocus.request();
  }
</script>

<svelte:window onfocus={() => void check()} />

<ul aria-label="Agents">
  {#each app.providers.list as provider (provider.id)}
    <li>
      <div class="name">
        <h3>{provider.name}</h3>
        <span>{providerStatusText(provider.status)}</span>
      </div>
      {#if provider.status.kind === "ready"}
        <button type="button" class="m-btn use" onclick={() => use(provider.id)}>
          Use {provider.name}
        </button>
      {:else}
        <AgentStep {provider} />
      {/if}
    </li>
  {/each}
</ul>
<div class="check">
  <button type="button" class="m-btn" disabled={checking} onclick={() => void check()}>
    {checking ? "Checking" : "Check again"}
  </button>
  <p>Mirno also checks when you come back to this window.</p>
</div>

<style>
  ul {
    display: grid;
    gap: 12px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    gap: 4px;
    padding: 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
  }
  .name {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
  }
  h3 {
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-weight: 600;
  }
  .name span,
  .check p {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .use {
    justify-self: start;
  }
  .check {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 12px;
    margin-top: 12px;
  }
  .check p {
    margin: 0;
  }
</style>
