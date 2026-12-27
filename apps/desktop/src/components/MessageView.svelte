<script lang="ts">
  import type { ArtifactId, ArtifactVersion } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { useApp } from "../context";
  import { humanizeTimestamps } from "../lib/text";
  import type { UiMessage, UiPart } from "../lib/state/conversation.svelte";
  import AccessCard from "./AccessCard.svelte";
  import AgentText from "./AgentText.svelte";
  import AreaNamesPreview from "./AreaNamesPreview.svelte";
  import MapPreview from "./MapPreview.svelte";
  import ProposalPreview from "./ProposalPreview.svelte";
  import ResultPreview from "./ResultPreview.svelte";
  import ToolActivityView from "./ToolActivity.svelte";
  import TurnProgress from "./TurnProgress.svelte";

  interface Props {
    message: UiMessage;
    /** Beside the data it was asked from, or among the other messages. */
    place?: "conversation" | "tab";
    /** In a tab: the results and drafts that belong there. The others stay in the conversation. */
    made?: readonly UiPart[];
    /** Takes a query of the message into the tab it was asked from. */
    onUse?: ((version: ArtifactVersion, from: ArtifactId) => void) | undefined;
  }

  let { message, place = "conversation", made = [], onUse }: Props = $props();
  const app = useApp();

  /** What Mirno notes about the turn, such as access that a local database gives by itself. */
  const notes = $derived([
    ...new Set(
      message.parts.flatMap((p) => (p.kind === "notice" ? [humanizeTimestamps(p.text)] : [])),
    ),
  ]);

  /**
   * In a tab the answer comes first. Notes stand below it, access that was given is over, and a map
   * of a single table shows nothing that the words do not say.
   */
  const aside = (part: UiPart): boolean =>
    place === "tab" &&
    (part.kind === "notice" ||
      (part.kind === "map" && part.tables.length < 2) ||
      ((part.kind === "artifact" || part.kind === "proposal") && !made.includes(part)) ||
      (part.kind === "access" && app.access.get(part.request.id)?.decision === "allowed"));

  /** What the agent does now stands at the end, with its time. It joins the others once it is done. */
  const underWay = (part: UiPart): boolean =>
    message.streaming && part.kind === "tool" && part.activity.state === "running";

  /** Consecutive tool parts collapse into one line. A note that comes again is not repeated. */
  type Group =
    { kind: "tools"; items: Extract<UiPart, { kind: "tool" }>[] } | { kind: "part"; part: UiPart };
  const groups = $derived.by((): Group[] => {
    const out: Group[] = [];
    const noted = new Set<string>();
    for (const part of message.parts) {
      if (aside(part) || underWay(part)) continue;
      if (part.kind === "notice") {
        if (noted.has(humanizeTimestamps(part.text))) continue;
        noted.add(humanizeTimestamps(part.text));
      }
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
        <ResultPreview part={group.part} {place} {onUse} />
      {:else if group.part.kind === "map"}
        <MapPreview part={group.part} />
      {:else if group.part.kind === "areaNames"}
        <AreaNamesPreview part={group.part} />
      {:else if group.part.kind === "proposal"}
        <ProposalPreview part={group.part} {place} />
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
    {#if place === "tab"}
      {#each notes as note (note)}<p class="note">{note}</p>{/each}
    {/if}
    <TurnProgress {message} {place} />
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
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    font-size: var(--mirno-text-chat);
    line-height: var(--mirno-leading-chat);
  }
  .note {
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
