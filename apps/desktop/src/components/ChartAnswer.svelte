<script lang="ts">
  import { Square } from "@lucide/svelte";
  import { StateNotice } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { untrack } from "svelte";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import MessageView from "./MessageView.svelte";
  import ResultPreview from "./ResultPreview.svelte";

  /**
   * What the agent prepared for this tab. The whole answer stands here while the conversation is
   * out of sight. Beside it, only the chart does, so nothing is said or asked twice.
   */
  let { tab }: { tab: QueryTab } = $props();
  const app = useApp();
  const ui = useUi();

  let region = $state<HTMLElement>();

  const answer = $derived(app.threads.conversations.answerTo(tab.asked));
  const conversation = $derived(
    tab.asked ? app.threads.conversations.conversations.get(tab.asked.threadId) : null,
  );
  /** The question is the last thing said until its answer begins. */
  const running = $derived(
    answer
      ? answer.streaming
      : tab.asked !== null && conversation?.messages.at(-1)?.id === tab.asked.messageId,
  );
  const beside = $derived(
    ui.conversationShown &&
      app.threads.conversations.active !== null &&
      app.threads.conversations.active === conversation,
  );
  const who = $derived(answer?.author ?? app.providers.selected?.name ?? "The agent");
  const results = $derived(answer?.parts.filter((part) => part.kind === "artifact") ?? []);
  const asksAccess = $derived(
    answer?.parts.some(
      (part) => part.kind === "access" && app.access.get(part.request.id)?.decision === "pending",
    ) ?? false,
  );

  const status = $derived.by(() => {
    if (running)
      return asksAccess
        ? `${who} waits for your decision on access.`
        : `${who} is preparing a chart.`;
    if (!answer || !beside || results.length > 0) return null;
    return `${who} prepared no chart. The conversation says why.`;
  });

  // The button that asked goes to sleep, so the focus moves to where the answer comes.
  let last = untrack(() => tab.asked);
  $effect(() => {
    const { asked } = tab;
    if (asked && asked !== last) region?.focus();
    last = asked;
  });
</script>

{#if tab.asked && (answer || running)}
  <section class="answer" bind:this={region} tabindex="-1" aria-label="Chart from the agent">
    {#if status}
      <div class="status">
        <p role="status">{status}</p>
        {#if running && tab.asked}
          {const threadId = $derived(tab.asked.threadId)}
          <button
            type="button"
            class="m-btn small"
            disabled={conversation?.stopping}
            onclick={() => void app.threads.composer.stop(threadId)}
          >
            <Square size={14} aria-hidden="true" />
            {conversation?.stopping ? "Stopping" : "Stop"}
          </button>
        {/if}
      </div>
    {/if}
    {#if answer && !beside}
      <MessageView message={answer} place="tab" />
    {:else}
      {#each results as part (part.artifactId + part.version)}
        <ResultPreview {part} place="tab" />
      {/each}
      {#if answer?.error}
        <StateNotice tone="production" compact title={answer.error.message} live="none" />
      {/if}
    {/if}
  </section>
{/if}

<style>
  .answer {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 12px;
    color: var(--mirno-muted);
  }
  .status p {
    margin: 0;
  }
</style>
