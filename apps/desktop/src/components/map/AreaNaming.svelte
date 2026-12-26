<script lang="ts">
  import type { AreaName } from "@mirno/contracts";
  import { StateNotice, counted } from "@mirno/views";
  import { useApp } from "../../context";
  import { NAME_AREAS } from "../../lib/ask-about";
  import type { Area } from "../../lib/map/areas";
  import type { MapTab } from "../../lib/state/tabs.svelte";
  import AgentAnswer from "../AgentAnswer.svelte";
  import ProviderDisclosure from "../ProviderDisclosure.svelte";

  /** Has the agent suggest names for the areas that nobody has named. The map shows them. */
  interface Props {
    tab: MapTab;
    /** The areas without a name of their own. */
    unnamed: readonly Area[];
    /** The names that are suggested for those, and not yet used. */
    suggested: AreaName[];
  }

  let { tab, unnamed, suggested }: Props = $props();
  const app = useApp();

  const ask = $derived(tab.naming);
  const provider = $derived(app.providers.selected);
  const wait = $derived(app.threads.composer.wait);
  const answer = $derived(app.threads.conversations.answerTo(ask.asked));

  function suggest(): void {
    void app.threads.composer.askAbout(ask, {
      connectionId: tab.connectionId,
      text: NAME_AREAS.question,
      about: {
        kind: "areas",
        areas: unnamed.map(({ tables }) => tables.map(({ schema, name }) => ({ schema, name }))),
      },
    });
  }

  async function use(): Promise<void> {
    if (await app.areaNames.give(tab.connectionId, suggested)) ask.clear();
  }
</script>

{#if suggested.length > 0}
  <div class="naming">
    <p>
      <span role="status">
        {answer?.author ?? "The agent"} suggests {counted(suggested.length, "name", "names")}. The
        map shows them. Nothing is saved yet.
      </span>
      <button type="button" class="m-btn small" onclick={() => void use()}>Use these names</button>
      <button type="button" class="m-btn small" onclick={() => ask.clear()}>Discard</button>
    </p>
  </div>
{:else if ask.asked && unnamed.length > 0}
  <div class="naming">
    <AgentAnswer {ask} label="Names from the agent" doing="is thinking of names" />
    {#if answer && !answer.streaming}
      <div>
        <button type="button" class="m-btn small" onclick={() => ask.clear()}>Close</button>
      </div>
    {/if}
  </div>
{:else if provider && unnamed.length > 0}
  <div class="naming">
    <p>
      <button
        type="button"
        class="m-btn small"
        disabled={wait !== null || app.threads.composer.sending}
        onclick={suggest}
      >
        {NAME_AREAS.label}
      </button>
      <span>
        {#if wait}{wait}{:else}{provider.name} answers. The names of the tables go along.
          <ProviderDisclosure {provider} />{/if}
      </span>
    </p>
    {#if ask.error}
      <StateNotice tone="production" compact title={ask.error.message} live="alert" />
    {/if}
  </div>
{/if}

<style>
  .naming {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    flex: none;
    gap: 8px;
    max-height: 50%;
    overflow: auto;
    padding: 0 16px 12px;
  }
  p {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  p .m-btn {
    flex: none;
  }
</style>
