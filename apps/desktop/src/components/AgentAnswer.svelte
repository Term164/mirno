<script lang="ts">
  import { Square } from "@lucide/svelte";
  import type { ArtifactId, ArtifactVersion } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { untrack } from "svelte";
  import { useApp, useUi } from "../context";
  import type { Ask } from "../lib/state/ask.svelte";
  import AreaNamesPreview from "./AreaNamesPreview.svelte";
  import MessageView from "./MessageView.svelte";
  import ProposalPreview from "./ProposalPreview.svelte";
  import ResultPreview from "./ResultPreview.svelte";

  /**
   * What the agent answered to a question asked here. The whole answer stands here while the
   * conversation is out of sight. Beside it, only what it made does, so nothing is said or asked
   * twice.
   */
  interface Props {
    ask: Ask;
    /** "Chart from the agent". */
    label: string;
    /** After its name, while it works: "is preparing a chart". */
    doing: string;
    /** After its name, when it is done and made nothing to show here. */
    elsewhere?: string;
    /** Takes a query it made into the tab. */
    onUse?: ((version: ArtifactVersion, from: ArtifactId) => void) | undefined;
  }

  let {
    ask,
    label,
    doing,
    elsewhere = "answered in the conversation beside this.",
    onUse,
  }: Props = $props();
  const app = useApp();
  const ui = useUi();

  let region = $state<HTMLElement>();

  const answer = $derived(app.threads.conversations.answerTo(ask.asked));
  const conversation = $derived(
    ask.asked ? app.threads.conversations.conversations.get(ask.asked.threadId) : null,
  );
  /** The question is the last thing said until its answer begins. */
  const running = $derived(
    answer
      ? answer.streaming
      : ask.asked !== null && conversation?.messages.at(-1)?.id === ask.asked.messageId,
  );
  const beside = $derived(
    ui.layout.conversationShown &&
      app.threads.conversations.active !== null &&
      app.threads.conversations.active === conversation,
  );
  const who = $derived(answer?.author ?? app.providers.selected?.name ?? "The agent");
  /** What stands here also beside the conversation. */
  const made = $derived(ask.made(answer?.parts ?? []));
  const asksAccess = $derived(
    answer?.parts.some(
      (part) => part.kind === "access" && app.access.get(part.request.id)?.decision === "pending",
    ) ?? false,
  );

  const status = $derived.by(() => {
    if (running)
      return asksAccess ? `${who} waits for your decision on access.` : `${who} ${doing}.`;
    if (!answer || !beside || made.length > 0) return null;
    return `${who} ${elsewhere}`;
  });

  $effect(() => {
    if (conversation?.unseen) conversation.unseen = false;
  });

  // The button that asked goes to sleep, so the focus moves to where the answer comes.
  let last = untrack(() => ask.asked);
  $effect(() => {
    const { asked } = ask;
    if (asked && asked !== last) region?.focus();
    last = asked;
  });

  // The question about access is tall. Once it is decided, the answer starts at the top again.
  let decided = untrack(() => !asksAccess);
  $effect(() => {
    if (!asksAccess && !decided) region?.scrollIntoView({ block: "start" });
    decided = !asksAccess;
  });
</script>

{#if ask.asked && (answer || running)}
  <section class="answer" bind:this={region} tabindex="-1" aria-label={label}>
    {#if status}
      <div class="status">
        <p role="status">{status}</p>
        {#if running && ask.asked}
          {const threadId = $derived(ask.asked.threadId)}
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
      <MessageView message={answer} place="tab" {made} {onUse} />
    {:else}
      {#each made as part, at (at)}
        {#if part.kind === "artifact"}
          <ResultPreview {part} place="tab" {onUse} />
        {:else if part.kind === "proposal"}
          <ProposalPreview {part} place="tab" />
        {:else if part.kind === "areaNames"}
          <AreaNamesPreview {part} />
        {/if}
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
