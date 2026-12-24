<script lang="ts">
  import { useApp } from "../context";
  import { aboutResult } from "../lib/ask-about";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import AgentAnswer from "./AgentAnswer.svelte";
  import AgentAsk from "./AgentAsk.svelte";

  /** Has the agent draft a change of the rows in front. A person decides on the draft. */
  let { tab }: { tab: QueryTab } = $props();
  const app = useApp();

  const answering = $derived.by(() => {
    const { asked } = tab.asks.change;
    return (
      asked !== null &&
      (app.threads.conversations.conversations.get(asked.threadId)?.running ?? false)
    );
  });
</script>

<div class="change-ask">
  {#if tab.asks.change.asked}
    <AgentAnswer ask={tab.asks.change} label="Change from the agent" doing="is drafting a change" />
    {#if !answering}
      <div>
        <button type="button" class="m-btn small" onclick={() => tab.asks.change.clear()}>
          Describe another change
        </button>
      </div>
    {/if}
  {:else}
    <AgentAsk
      ask={tab.asks.change}
      title="What should change in these rows?"
      focus
      field={{
        label: "Describe a change",
        placeholder: "Which rows, and what should be in them?",
      }}
      goesAlong="It only drafts the change. You see the old and new values and decide. This tab and the name of its table go along."
      question={(text) =>
        aboutResult(tab, `${text}\n\nDraft this as a change of the rows of the attached tab.`)}
    />
  {/if}
</div>

<style>
  .change-ask {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    flex: none;
    gap: 12px;
    padding: 8px 20px 12px;
  }
</style>
