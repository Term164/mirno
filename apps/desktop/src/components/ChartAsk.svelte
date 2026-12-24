<script lang="ts">
  import type { Cell, ResultColumn } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { NEXT_ACTION_LABELS } from "../lib/next-actions";
  import { providerStatusText } from "../lib/rules/provider";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { PICK_A_CHART, chartIdeas } from "../lib/suggest";
  import ProviderDisclosure from "./ProviderDisclosure.svelte";

  /** Asks the agent for a chart of a tab, with a button or in the person's own words. */
  interface Props {
    tab: QueryTab;
    /** With the types that the loaded values show. */
    columns: readonly ResultColumn[];
    rows: readonly (readonly Cell[])[];
  }

  let { tab, columns, rows }: Props = $props();
  const app = useApp();
  const ui = useUi();
  const id = $props.id();

  let words = $state("");

  const provider = $derived(app.providers.selected);
  const catalog = $derived(app.connections.catalogs.get(tab.connectionId)?.catalog ?? null);
  $effect(() => {
    if (!app.connections.catalogs.has(tab.connectionId) && app.connection(tab.connectionId))
      void app.connections.loadCatalog(tab.connectionId);
  });
  const ideas = $derived(chartIdeas(columns, rows, catalog));
  const shown = $derived(tab.active?.chart != null || tab.asked !== null);

  /** Why nothing can be asked now. */
  const wait = $derived.by(() => {
    if (provider && provider.status.kind !== "ready")
      return `${provider.name}: ${providerStatusText(provider.status)}.`;
    if (app.threads.conversations.active?.running)
      return "The agent is still answering. Stop it or wait for it to finish.";
    return null;
  });
  const blocked = $derived(wait !== null || app.threads.composer.sending);

  function ask(question: string): void {
    if (!blocked) void app.threads.composer.askAbout(tab, question);
  }

  function askInWords(event: SubmitEvent): void {
    event.preventDefault();
    const text = words.trim();
    if (text === "" || blocked) return;
    words = "";
    // The words of a person need not say that they want a chart, and the answer belongs here.
    ask(`${text}\n\nShow it as a chart of the attached tab.`);
  }
</script>

<section class="ask" aria-labelledby="{id}-title">
  <h2 id="{id}-title">{shown ? "Want to see something else?" : "What do you want to see?"}</h2>
  <div class="ideas">
    <button
      type="button"
      class={["m-btn", !shown && "primary"]}
      disabled={blocked}
      onclick={() => ask(PICK_A_CHART.question)}
    >
      {PICK_A_CHART.label}
    </button>
    {#each ideas as idea (idea.label)}
      <button type="button" class="m-btn" disabled={blocked} onclick={() => ask(idea.question)}>
        {idea.label}
      </button>
    {/each}
  </div>
  <form onsubmit={askInWords}>
    <input
      class="m-input"
      aria-label="Describe a chart"
      placeholder="Or describe a chart"
      bind:value={words}
    />
    <button type="submit" class="m-btn" disabled={blocked || words.trim() === ""}>Ask</button>
  </form>
  {#if tab.askError}
    <StateNotice
      tone="production"
      compact
      title={tab.askError.message}
      live="alert"
      actions={tab.askError.nextAction === "openProviderSetup"
        ? [
            {
              label: NEXT_ACTION_LABELS.openProviderSetup ?? "Open provider setup",
              onclick: () => ui.openSettings("providers"),
            },
          ]
        : []}
    />
  {/if}
  {#if provider}
    <p class="who">
      {#if wait}{wait}{:else}{provider.name} prepares it. <ProviderDisclosure {provider} />{/if}
    </p>
  {/if}
</section>

<style>
  .ask {
    display: grid;
    gap: 12px;
    padding: 8px 0;
  }
  h2 {
    margin: 0;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 600;
  }
  .ideas {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .ideas .m-btn {
    max-width: 100%;
    overflow-wrap: anywhere;
  }
  form {
    display: flex;
    gap: 8px;
    max-width: 68ch;
  }
  .m-input {
    flex: 1;
    min-width: 0;
  }
  .who {
    margin: 0;
    max-width: 68ch;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
