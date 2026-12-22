<script lang="ts">
  import {
    ChangeReviewCard,
    ReceiptCard,
    SqlView,
    StateNotice,
    TargetBadge,
    formatUtc,
  } from "@mirno/views";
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
    return secondsUntil(state.expiresAt, app.now);
  });
  const others = $derived(app.projectConnections.filter((c) => c.id !== connection?.id));
</script>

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
        Proposed by {proposal.actor.kind === "agent" ? "an agent" : "you"} on {connection.name} · {formatUtc(
          proposal.createdAt,
        )}
      </p>
    </header>

    {#if state?.kind === "draft"}
      <StateNotice
        tone="info"
        title="Draft. No changes have been made."
        body="This change has not been previewed yet. Review is not available until Mirno has checked it against {connection.name} and shown exactly which rows would change."
        live="status"
      />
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
    {:else if state?.kind === "expired"}
      <StateNotice
        tone="review"
        title="The preview expired"
        body="Nothing was changed. A new preview is needed before anyone can review this."
        live="status"
      />
    {:else if state?.kind === "ineligible"}
      <StateNotice
        tone="review"
        title="This cannot be reviewed"
        body={state.reason}
        live="status"
      />
    {:else if state?.kind === "discarded"}
      <StateNotice tone="neutral" title="Discarded. No changes were made." live="status" />
    {:else if state?.kind === "executing"}
      <StateNotice
        tone="info"
        title="Applying the change"
        body="This window cannot cancel it. The result appears here when the database answers."
        live="status"
      />
    {:else if state?.kind === "conflict"}
      <StateNotice
        tone="review"
        title="The data changed since the preview"
        body="{state.summary} Nothing was changed. {state.rows.length} {state.rows.length === 1
          ? 'row differs'
          : 'rows differ'}."
        live="status"
      />
    {:else if state?.kind === "failed"}
      <StateNotice
        tone="production"
        title="The change failed"
        body={state.error.message}
        live="alert"
      />
    {/if}

    {#if (state?.kind === "committed" || state?.kind === "outcomeUnknown") && receipt}
      <ReceiptCard
        {receipt}
        environment={connection.environment}
        permission={connection.permission}
        connectionName={connection.name}
      />
    {:else if state?.kind === "outcomeUnknown"}
      <StateNotice
        tone="review"
        title="The outcome is not known"
        body="The database connection was lost while applying this change. Check the database before trying again."
        live="status"
      />
    {/if}

    {#if state?.kind !== "discarded" && state?.kind !== "committed" && others.length > 0}
      <div class="copy">
        {#each others as other (other.id)}
          <button type="button" onclick={() => void app.proposals.copy(proposal.id, other.id)}>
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
  .copy button {
    min-height: 28px;
    padding: 0 12px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
</style>
