<script lang="ts">
  import type { Provider, ThreadId } from "@mirno/contracts";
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
  const summaries = $derived(app.threads.composer.summaries);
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
      body="You can send a summary along. Nothing is sent unless you open it."
      live="status"
      actions={[{ label: "Review summary", onclick: () => void open() }]}
    />
  </div>
{:else if offer}
  <div class="summary">
    <header>
      <label for="summary-text">Summary for {provider.name}</label>
      <button type="button" class="m-btn" onclick={() => void leaveOut()}>Leave it out</button>
    </header>
    <textarea
      id="summary-text"
      bind:this={area}
      rows="7"
      aria-describedby="summary-help"
      value={offer.text}
      oninput={(e) => summaries.write(threadId, provider.id, e.currentTarget.value)}></textarea>
    <p id="summary-help">
      This text goes to {provider.name} with your next message.
      {#if provider.leavesDevice}<strong>It leaves this device.</strong>{/if}
      Answers are left out, but questions, queries and titles can hold values from your data too. Read
      it, and change what you like.
    </p>
    {#if offer.isBehind}
      <p role="status">
        More was answered since you wrote this.
        <button type="button" class="m-btn" onclick={() => void open()}>
          Start from a new draft
        </button>
      </p>
    {/if}
  </div>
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
