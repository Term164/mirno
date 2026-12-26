<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { ChangedValues, SqlView, TargetBadge } from "@mirno/views";
  import { useApp } from "../context";
  import { changeStatus, changesOff, isReviewable, receiptOf } from "../lib/rules/proposal-state";
  import { stateAt } from "../lib/rules/preview";
  import type { UiPart } from "../lib/state/conversation.svelte";
  import AgentCard from "./AgentCard.svelte";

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
      app.threads.conversations
        .madeInFront()
        .some((p) => p.kind === "proposal" && p.proposalId === part.proposalId),
  );
  const off = $derived(connection ? changesOff(connection) : null);
</script>

{#snippet standing()}
  {#if proposal && current}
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
  {/if}
{/snippet}

<AgentCard kind="Change" title={part.title} facts={proposal ? standing : undefined}>
  {#snippet buttons()}
    <button
      type="button"
      class="m-btn small"
      aria-label="Open {part.title}"
      onclick={() => void app.proposals.open(part.proposalId)}
    >
      Open
    </button>
  {/snippet}
  {#if proposal && current}
    {#if inFront}
      <p class="hint">Open beside this conversation.</p>
    {:else if inTab}
      <p class="hint">Shown in the tab beside this conversation.</p>
    {:else}
      {#if plan}
        <ChangedValues action={plan.action} rows={plan.rows} max={defaults.changeTab.rowsListed} />
      {:else}
        <div class="mirno-exact">
          <SqlView
            sql={proposal.proposedSql}
            dialect={connection?.dialect ?? null}
            label="Proposed SQL of {part.title}"
          />
        </div>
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
</AgentCard>
