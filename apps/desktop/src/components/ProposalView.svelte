<script lang="ts">
  import {
    ChangeReviewCard,
    ReceiptCard,
    SqlView,
    StateNotice,
    TargetBadge,
    formatUtc,
  } from "@mirno/views";
  import { actorLabel } from "../lib/rules/grants";
  import { proposalNotice } from "../lib/rules/proposal-state";
  import { secondsUntil } from "../lib/rules/preview";
  import { useApp } from "../context";
  import type { ProposalTab } from "../lib/state/tabs.svelte";

  interface Props {
    tab: ProposalTab;
  }

  let { tab }: Props = $props();
  const app = useApp();

  const proposal = $derived(app.proposals.list.find((p) => p.id === tab.proposalId) ?? null);
  const connection = $derived(app.connection(proposal?.target.connectionId));
  const state = $derived(proposal?.state);
  const receipt = $derived.by(() => {
    if (!state || (state.kind !== "committed" && state.kind !== "outcomeUnknown")) return null;
    const id = state.receiptId;
    return app.proposals.receipts.find((r) => r.id === id) ?? null;
  });
  const secondsRemaining = $derived.by(() => {
    if (state?.kind !== "previewed") return null;
    return secondsUntil(state.expiresAt, app.clock.now);
  });
  const notice = $derived(proposalNotice(state, connection?.name ?? ""));
  const others = $derived(app.projectConnections.filter((c) => c.id !== connection?.id));
</script>

{#snippet status()}
  {#if notice}
    <StateNotice tone={notice.tone} title={notice.title} body={notice.body} live={notice.live} />
  {/if}
{/snippet}

<div class="proposal">
  {#if !proposal || !connection}
    <StateNotice
      tone="neutral"
      title="This proposal is not available"
      body="It may belong to another project or has been removed."
    />
  {:else}
    <header>
      <h2>{proposal.title}</h2>
      <p class="intent">{proposal.intent}</p>
      <p class="meta">
        Proposed by {actorLabel(proposal.actor)} on {connection.name} · {formatUtc(
          proposal.createdAt,
        )}
      </p>
    </header>

    {#if state?.kind === "draft"}
      {@render status()}
      <h3>Proposed SQL</h3>
      <SqlView
        sql={proposal.proposedSql}
        dialect={connection.dialect}
        label="Proposed SQL, not run"
      />
    {:else if state?.kind === "previewed" && app.project}
      <ChangeReviewCard
        projectName={app.project.name}
        environment={connection.environment}
        permission={connection.permission}
        database={proposal.target.database}
        dialect={connection.dialect}
        plan={state.plan}
        recovery={state.recovery}
        {secondsRemaining}
        review={{ mode: "inspect", onOpenReview: () => void app.proposals.openReview(proposal.id) }}
        cancelLabel="Discard"
        onCancel={() => void app.proposals.discard(proposal.id)}
      />
    {:else if state?.kind !== "outcomeUnknown"}
      {@render status()}
    {/if}

    {#if (state?.kind === "committed" || state?.kind === "outcomeUnknown") && receipt}
      <ReceiptCard
        {receipt}
        environment={connection.environment}
        permission={connection.permission}
        connectionName={connection.name}
      />
    {:else if state?.kind === "outcomeUnknown"}
      {@render status()}
    {/if}

    {#if state?.kind !== "discarded" && state?.kind !== "committed" && others.length > 0}
      <div class="copy">
        {#each others as other (other.id)}
          <button
            type="button"
            class="m-btn"
            onclick={() => void app.proposals.copy(proposal.id, other.id)}
          >
            Copy to {other.name}
            <TargetBadge
              environment={other.environment}
              permission={other.permission}
              snapshotAt={other.snapshotAt ?? null}
            />
          </button>
        {/each}
        <span class="hint">A copy is a new draft. Nothing runs.</span>
      </div>
    {/if}
  {/if}
</div>

<style>
  .proposal {
    height: 100%;
    overflow: auto;
    padding: 16px 20px;
    display: grid;
    gap: 12px;
    align-content: start;
    max-width: 880px;
  }
  h2 {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
  }
  h3 {
    font-size: var(--mirno-text-chat);
  }
  .intent {
    margin-top: 4px;
  }
  .meta,
  .hint {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .copy {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
</style>
