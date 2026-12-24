<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { ChangedValues, SqlView, TargetBadge } from "@mirno/views";
  import { useApp } from "../context";
  import { answerInFront } from "../lib/ask-about";
  import { changeStatus, changesOff, isReviewable, receiptOf } from "../lib/rules/proposal-state";
  import { stateAt } from "../lib/rules/preview";
  import type { UiPart } from "../lib/state/conversation.svelte";

  /** A change the agent drafted, where it says so. A person can go on to the review from here. */
  interface Props {
    part: Extract<UiPart, { kind: "proposal" }>;
    /** Where it is shown: in the conversation, or in the tab the change was asked for from. */
    place?: "conversation" | "tab";
  }

  let { part, place = "conversation" }: Props = $props();
  const app = useApp();

  const proposal = $derived(app.proposals.find(part.proposalId));
  const connection = $derived(app.connection(proposal?.target.connectionId));
  const current = $derived(proposal ? stateAt(proposal.state, app.clock.now) : null);
  const plan = $derived(current?.kind === "previewed" ? current.plan : null);
  const inFront = $derived.by(() => {
    const { active } = app.tabs;
    return active?.kind === "proposal" && active.proposalId === part.proposalId;
  });
  /** The tab in front asked for it and shows it. */
  const inTab = $derived(
    place === "conversation" &&
      (answerInFront(app)?.parts.some(
        (p) => p.kind === "proposal" && p.proposalId === part.proposalId,
      ) ??
        false),
  );
  const off = $derived(connection ? changesOff(connection) : null);
</script>

<section class="card" aria-label="Change: {part.title}">
  <header>
    <p class="title">{part.title}</p>
    <button
      type="button"
      class="m-btn small"
      aria-label="Open {part.title}"
      onclick={() => void app.proposals.open(part.proposalId)}
    >
      Open
    </button>
  </header>
  {#if proposal && current}
    <p class="facts">
      {#if connection}
        <TargetBadge
          environment={connection.environment}
          permission={connection.permission}
          snapshotAt={connection.snapshotAt ?? null}
          name={connection.name}
          showName
          whereOnly
        />
      {/if}
      <span>{changeStatus(current, receiptOf(proposal, app.proposals.receipts))}</span>
    </p>
    {#if inFront}
      <p class="hint">Open beside this conversation.</p>
    {:else if inTab}
      <p class="hint">Shown in the tab beside this conversation.</p>
    {:else}
      {#if plan}
        <ChangedValues rows={plan.rows} max={defaults.changeTab.rowsListed} />
      {:else}
        <SqlView
          sql={proposal.proposedSql}
          dialect={connection?.dialect ?? null}
          label="Proposed SQL of {part.title}"
        />
      {/if}
      {#if off}
        <p class="hint">Mirno cannot apply this change. {off}</p>
      {:else if connection && isReviewable(current)}
        <div>
          <button
            type="button"
            class="m-btn primary"
            title="Shows the old and new values. Nothing is saved until you approve it."
            disabled={app.proposals.reviewing !== null}
            onclick={() => void app.proposals.openReview(proposal.id)}
          >
            Review change
          </button>
        </div>
      {/if}
    {/if}
  {/if}
</section>

<style>
  .card {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    padding: 8px 12px 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-canvas);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  header .m-btn {
    flex: none;
  }
  .title {
    min-width: 0;
    margin: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 12px;
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .hint {
    margin: 0;
    color: var(--mirno-muted);
  }
</style>
