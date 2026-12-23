<script lang="ts">
  import { defaults, type Provider, type ThreadId } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { tick } from "svelte";
  import { useApp } from "../context";
  import { listOf } from "../lib/text";

  interface Props {
    threadId: ThreadId;
    provider: Provider;
  }

  let { threadId, provider }: Props = $props();
  const app = useApp();
  const summaries = $derived(app.threads.summaries);
  const offer = $derived(summaries.offer(threadId, provider.id));

  let area = $state<HTMLTextAreaElement>();
  let notice = $state<HTMLDivElement>();

  $effect(() => void summaries.look(threadId, provider.id));

  async function open(): Promise<void> {
    summaries.review(threadId, provider.id);
    await tick();
    area?.focus();
  }

  async function leaveOut(): Promise<void> {
    summaries.leaveOut(threadId, provider.id);
    await tick();
    notice?.querySelector("button")?.focus();
  }
</script>

{#if offer && offer.text === null}
  <div bind:this={notice}>
    <StateNotice
      tone="neutral"
      compact
      title="{provider.name} has not seen what {listOf(offer.draft.answeredBy)} answered here."
      body="Send a summary along, or ask without one."
      live="status"
      actions={[{ label: "Review summary", onclick: () => void open() }]}
    />
  </div>
{:else if offer}
  <section class="summary" aria-label="Summary for {provider.name}">
    <header>
      <label for="summary-text">Summary for {provider.name}</label>
      <button type="button" class="m-btn" onclick={() => void leaveOut()}>Leave it out</button>
    </header>
    <textarea
      id="summary-text"
      bind:this={area}
      rows="7"
      maxlength={defaults.limits.agentSummaryMaxChars}
      aria-describedby="summary-help"
      value={offer.text}
      oninput={(e) => summaries.write(threadId, provider.id, e.currentTarget.value)}></textarea>
    <p id="summary-help">
      This text goes to {provider.name} with your next message.
      {#if provider.leavesDevice}<strong>It leaves this device.</strong>{/if}
      Answers are left out, because they can hold values from your data. You can change anything.
    </p>
  </section>
{/if}

<style>
  .summary {
    display: grid;
    gap: 4px;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  label {
    font-weight: 600;
  }
  textarea {
    resize: vertical;
    min-height: 56px;
    max-height: 40vh;
    padding: 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-canvas);
    color: var(--mirno-ink);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-chat);
  }
  p {
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  strong {
    color: var(--mirno-ink);
  }
</style>
