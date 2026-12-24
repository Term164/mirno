<script lang="ts">
  import { FileText } from "@lucide/svelte";
  import { StateNotice } from "@mirno/views";
  import { useApp } from "../context";
  import { humanizeTimestamps } from "../lib/text";
  import type { UiMessage, UiPart } from "../lib/state/conversation.svelte";
  import AccessCard from "./AccessCard.svelte";
  import AgentText from "./AgentText.svelte";
  import MapPreview from "./MapPreview.svelte";
  import ResultPreview from "./ResultPreview.svelte";
  import ToolActivityView from "./ToolActivity.svelte";

  interface Props {
    message: UiMessage;
    /** Beside the data it was asked from, or among the other messages. */
    place?: "conversation" | "tab";
  }

  let { message, place = "conversation" }: Props = $props();
  const app = useApp();

  /** Consecutive tool parts collapse into one line. */
  type Group =
    { kind: "tools"; items: Extract<UiPart, { kind: "tool" }>[] } | { kind: "part"; part: UiPart };
  const groups = $derived.by((): Group[] => {
    const out: Group[] = [];
    for (const part of message.parts) {
      if (part.kind === "tool") {
        const last = out.at(-1);
        if (last?.kind === "tools") last.items.push(part);
        else out.push({ kind: "tools", items: [part] });
      } else out.push({ kind: "part", part });
    }
    return out;
  });
</script>

{#if message.role === "user"}
  <div class="user">
    {#each message.parts as part, i (i)}
      {#if part.kind === "text"}
        <p>{part.text}</p>
      {:else if part.kind === "summary"}
        <details>
          <summary>Summary you sent along</summary>
          <p>{part.text}</p>
        </details>
      {/if}
    {/each}
  </div>
{:else}
  <article
    class="agent"
    aria-label="{message.author ?? 'Agent'} reply"
    aria-busy={message.streaming}
  >
    {#each groups as group, i (i)}
      {#if group.kind === "tools"}
        <ToolActivityView activities={group.items.map((t) => t.activity)} />
      {:else if group.part.kind === "text"}
        <AgentText text={group.part.text} />
      {:else if group.part.kind === "artifact"}
        <ResultPreview part={group.part} {place} />
      {:else if group.part.kind === "map"}
        <MapPreview part={group.part} />
      {:else if group.part.kind === "proposal"}
        {const part = $derived(group.part)}
        <button type="button" class="link" onclick={() => void app.proposals.open(part.proposalId)}>
          <FileText size={14} aria-hidden="true" />
          {part.title} · change proposal
        </button>
      {:else if group.part.kind === "access"}
        {const card = $derived(app.access.get(group.part.request.id))}
        {#if card}<AccessCard {card} />{/if}
      {:else if group.part.kind === "notice"}
        <StateNotice
          tone="neutral"
          compact
          title={humanizeTimestamps(group.part.text)}
          live="none"
        />
      {/if}
    {/each}
    {#if message.streaming && message.parts.length === 0}<p class="working" role="status">
        Working.
      </p>{/if}
    {#if message.error}<StateNotice
        tone="production"
        compact
        title="The agent stopped"
        body={message.error.message}
        live="alert"
      />{/if}
    {#if message.outcome === "stopped"}<StateNotice
        tone="neutral"
        compact
        title="Stopped. Nothing further ran."
        live="none"
      />{/if}
  </article>
{/if}

<style>
  .user {
    padding: 8px 12px;
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-header-fill);
    color: var(--mirno-muted);
    overflow-wrap: anywhere;
  }
  .user p {
    margin: 0;
    white-space: pre-wrap;
  }
  .user details {
    margin-bottom: 4px;
    font-size: var(--mirno-text-meta);
  }
  .user summary {
    min-height: var(--mirno-hit);
    cursor: pointer;
  }
  .agent {
    display: grid;
    gap: 8px;
    font-size: var(--mirno-text-chat);
    line-height: var(--mirno-leading-chat);
  }
  .link {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    justify-self: start;
    min-height: var(--mirno-hit);
    padding: 0;
    border: 0;
    background: none;
    color: var(--mirno-accent);
    font-weight: 600;
    text-align: left;
  }
  .link:hover {
    text-decoration: underline;
  }
  .working {
    margin: 0;
    color: var(--mirno-muted);
  }
</style>
