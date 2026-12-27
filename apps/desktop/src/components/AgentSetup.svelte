<script lang="ts">
  import { Check } from "@lucide/svelte";
  import { useApp } from "../context";
  import { announcer } from "../lib/announce.svelte";
  import { prefs } from "../lib/prefs.svelte";
  import { canBeAsked, providerStatusText } from "../lib/rules/provider";
  import AgentStep from "./AgentStep.svelte";

  /**
   * The agents Mirno knows, and how to get one while none can be asked. Mirno shows the commands
   * and runs none of them. A person runs them in a terminal, so it looks again when they come back
   * to the window.
   */
  interface Props {
    /** Below the title of the place it stands in. */
    level: 2 | 3;
    /** An agent can be asked now, and the button that was pressed is gone. */
    onReady: () => void;
  }

  let { level, onReady }: Props = $props();
  const app = useApp();
  const checking = $derived(app.providers.refreshing);
  const selected = $derived(app.providers.selected);
  const usable = $derived(canBeAsked(selected));

  async function check(): Promise<void> {
    if (checking || usable) return;
    await app.providers.refresh();
    // The place around this list can be gone by now, so its own derived values may be old.
    const { selected } = app.providers;
    if (!selected || !canBeAsked(selected)) return;
    announcer.say(`${selected.name}: ${providerStatusText(selected.status)}.`);
    onReady();
  }

  function use(id: string): void {
    prefs.setProvider(id, null);
    onReady();
  }
</script>

<svelte:window onfocus={() => void check()} />

<ul aria-label="Agents">
  {#each app.providers.list as provider (provider.id)}
    <li>
      <div class="name">
        <svelte:element this={`h${level}`} class="agent">{provider.name}</svelte:element>
        <span class="status">{providerStatusText(provider.status)}</span>
        {#if usable && provider.id === selected?.id}
          <span class="mine"><Check size={16} aria-hidden="true" />Answers your questions</span>
        {:else if provider.status.kind === "ready"}
          <button type="button" class="m-btn" onclick={() => use(provider.id)}>
            Use {provider.name}
          </button>
        {/if}
      </div>
      {#if !usable && provider.status.kind !== "ready"}<AgentStep {provider} />{/if}
    </li>
  {/each}
</ul>
{#if !usable}
  <div class="check">
    <button type="button" class="m-btn" disabled={checking} onclick={() => void check()}>
      {checking ? "Checking" : "Check again"}
    </button>
    <p>Mirno also checks when you come back to this window.</p>
  </div>
{/if}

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
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 12px;
    min-height: var(--mirno-row-height);
  }
  .agent {
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-weight: 600;
  }
  .mine {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .name :is(.m-btn, .mine) {
    margin-left: auto;
  }
  .status,
  .check p {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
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
