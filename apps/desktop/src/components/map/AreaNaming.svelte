<script lang="ts">
  import { StateNotice, counted } from "@mirno/views";
  import { tick, untrack } from "svelte";
  import { useApp } from "../../context";
  import { NAME_AREAS } from "../../lib/ask-about";
  import type { MapNaming } from "../../lib/state/map-naming.svelte";
  import AgentAnswer from "../AgentAnswer.svelte";
  import ProviderDisclosure from "../ProviderDisclosure.svelte";

  /** Has the agent suggest names for the areas that nobody has named. The map shows them. */
  interface Props {
    naming: MapNaming;
    /** The keyboard was here, and nothing is left to go on with. */
    onLeave: () => void;
  }

  let { naming, onLeave }: Props = $props();
  const app = useApp();

  const ask = $derived(naming.tab.naming);
  const provider = $derived(app.providers.selected);
  const wait = $derived(app.threads.composer.wait);
  const count = $derived(naming.suggested.length);

  const step = $derived.by(() => {
    if (count > 0) return "decide";
    if (naming.undo) return "done";
    if (naming.tab.offered) return "nothing";
    if (ask.asked && naming.unnamed.length > 0) return "wait";
    return provider && naming.unnamed.length > 0 ? "ask" : null;
  });

  let row = $state<HTMLElement>();
  let last = untrack(() => step);
  // Each step takes away the button that led to it. The keyboard goes on at what came instead.
  $effect(() => {
    const now = step;
    if (now === last) return;
    last = now;
    void tick().then(() => {
      if (document.activeElement !== document.body) return;
      const next = row?.querySelector<HTMLElement>("[data-next]");
      if (next) next.focus({ preventScroll: true });
      else if (now === null) onLeave();
    });
  });

  function suggest(): void {
    naming.forget();
    void app.threads.composer.askAbout(ask, {
      connectionId: naming.tab.connectionId,
      text: NAME_AREAS.question,
      about: {
        kind: "areas",
        areas: naming.unnamed.map(({ tables }) =>
          tables.map(({ schema, name }) => ({ schema, name })),
        ),
      },
    });
  }
</script>

{#if step !== null}
  <div class="naming" bind:this={row}>
    {#if step === "decide"}
      <p>
        <span role="status" tabindex="-1" data-next>
          {naming.answer?.author ?? "The agent"} suggests {counted(count, "name", "names")}, shown
          below. Nothing is saved yet.
        </span>
        <button type="button" class="m-btn small" onclick={() => void naming.use()}>
          {count === 1 ? "Use this name" : "Use these names"}
        </button>
        <button type="button" class="m-btn small" onclick={() => naming.tab.clearNames()}>
          Discard
        </button>
      </p>
    {:else if step === "nothing"}
      <p>
        <span role="status" tabindex="-1" data-next>
          These areas have a name already, or their tables are gone.
        </span>
        <button type="button" class="m-btn small" onclick={() => naming.tab.clearNames()}>
          Close
        </button>
      </p>
    {:else if step === "wait"}
      <AgentAnswer {ask} label="Names from the agent" doing="is thinking of names" />
      {#if naming.answer && !naming.answer.streaming}
        <div>
          <button type="button" class="m-btn small" onclick={() => naming.tab.clearNames()}>
            Close
          </button>
        </div>
      {/if}
    {:else if step === "done"}
      <p>
        <span role="status" tabindex="-1" data-next>{naming.undo?.text}</span>
        <button type="button" class="m-btn small" onclick={() => void naming.takeBack()}>
          Undo
        </button>
        <button type="button" class="m-btn small" onclick={() => naming.forget()}>Close</button>
      </p>
    {:else if provider}
      <p>
        <button
          type="button"
          class="m-btn small"
          disabled={wait !== null || app.threads.composer.sending}
          onclick={suggest}
          data-next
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
    /* The ring of what has the focus would be cut off at the edge. */
    padding: 4px 16px 12px;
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
