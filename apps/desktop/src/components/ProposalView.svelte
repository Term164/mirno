<script lang="ts">
  import type { ReceiptId } from "@mirno/contracts";
  import {
    ChangeReviewCard,
    ReceiptCard,
    RowChanges,
    SqlView,
    StateNotice,
    TargetBadge,
    formatUtc,
    type NoticeAction,
  } from "@mirno/views";
  import { CopyFeedback } from "../lib/clipboard.svelte";
  import { actorLabel } from "../lib/rules/grants";
  import {
    RECEIPT_ACTION_LABELS,
    changesOff,
    conflictWords,
    isReviewable,
    proposalNotice,
    receiptActions,
    type ReceiptAction,
    receiptOf,
  } from "../lib/rules/proposal-state";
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
  const receipt = $derived(proposal ? receiptOf(proposal, app.proposals.receipts) : null);
  const secondsRemaining = $derived.by(() => {
    if (state?.kind !== "previewed") return null;
    return secondsUntil(state.expiresAt, app.clock.now);
  });
  const notice = $derived(proposalNotice(state, connection?.name ?? ""));
  const off = $derived(connection ? changesOff(connection) : null);
  const canDiscard = $derived(
    state?.kind === "draft" || state?.kind === "expired" || state?.kind === "ineligible",
  );
  const copied = new CopyFeedback();

  const run: Record<ReceiptAction, (id: ReceiptId) => Promise<void>> = {
    revert: (id) => app.proposals.revert(id),
    check: (id) => app.proposals.checkOutcome(id),
    markSaved: (id) => app.proposals.settle(id, true),
    markNotSaved: (id) => app.proposals.settle(id, false),
    forget: (id) => app.proposals.forget(id),
  };
  const receiptButtons = $derived.by((): NoticeAction[] => {
    if (!receipt) return [];
    const { id } = receipt;
    const wait = app.proposals.working ? { disabled: true } : {};
    return receiptActions(receipt, app.clock.now).map((action) => ({
      label: RECEIPT_ACTION_LABELS[action],
      onclick: () => void run[action](id),
      ...wait,
    }));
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
      {#if proposal.intent}<p class="intent">{proposal.intent}</p>{/if}
      <p class="meta">
        Proposed by {actorLabel(proposal.actor)} on {connection.name} · {formatUtc(
          proposal.createdAt,
        )}
      </p>
    </header>

    {#if state?.kind === "previewed" && app.project}
      <ChangeReviewCard
        projectName={app.project.name}
        environment={connection.environment}
        connectionName={connection.name}
        endpoint={connection.endpoint}
        database={proposal.target.database}
        server={state.server}
        dialect={connection.dialect}
        plan={state.plan}
        recovery={state.recovery}
        {secondsRemaining}
        review={{ mode: "inspect", onOpenReview: () => void app.proposals.openReview(proposal.id) }}
        cancelLabel="Discard"
        onCancel={() => void app.proposals.discard(proposal.id)}
      />
    {:else if receipt}
      <ReceiptCard
        {receipt}
        environment={connection.environment}
        permission={connection.permission}
        connectionName={connection.name}
        actions={receiptButtons}
      />
    {:else if notice}
      <StateNotice tone={notice.tone} title={notice.title} body={notice.body} live={notice.live} />
    {/if}

    {#if state?.kind === "conflict"}
      <RowChanges rows={state.rows} words={conflictWords(proposal)} label="Rows that differ" />
    {/if}

    {#if state && state.kind !== "previewed" && isReviewable(state)}
      {#if off}
        <StateNotice tone="review" compact title="Mirno cannot apply this change" body={off} />
      {/if}
      <div class="row">
        {#if !off}
          <button
            type="button"
            class="m-btn primary"
            onclick={() => void app.proposals.openReview(proposal.id)}
          >
            Open review window
          </button>
        {/if}
        {#if canDiscard}
          <button
            type="button"
            class="m-btn"
            onclick={() => void app.proposals.discard(proposal.id)}
          >
            Discard
          </button>
        {/if}
      </div>
    {/if}

    {#if proposal.proposedSql && state?.kind !== "previewed"}
      <div class="row">
        <h3>{receipt ? "SQL" : "Proposed SQL"}</h3>
        <button
          type="button"
          class="m-btn"
          onclick={() => void copied.copy(proposal.proposedSql, true, "SQL copied")}
        >
          {copied.copied ? "Copied" : "Copy SQL"}
        </button>
        {#if copied.refused}<span class="hint">The clipboard is not available.</span>{/if}
      </div>
      <SqlView
        sql={proposal.proposedSql}
        dialect={connection.dialect}
        label={receipt ? "SQL of this change" : "Proposed SQL, not run"}
      />
    {/if}

    {#if state?.kind !== "discarded" && !receipt && !proposal.reverts && others.length > 0}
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
  .row,
  .copy {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
</style>
