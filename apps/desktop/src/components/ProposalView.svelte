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
    receiptCopy,
    type NoticeAction,
  } from "@mirno/views";
  import { CopyFeedback } from "../lib/clipboard.svelte";
  import { actorLabel } from "../lib/rules/grants";
  import { dumpsFor, testsOf } from "../lib/rules/dump-tests";
  import {
    QUIET_RECEIPT_ACTIONS,
    RECEIPT_ACTION_LABELS,
    RECEIPT_ACTION_NOTES,
    canDiscard,
    cardOf,
    changeStatus,
    changesOff,
    conflictWords,
    isReviewable,
    proposalNotice,
    receiptActions,
    removedNotice,
    type ReceiptAction,
    receiptOf,
  } from "../lib/rules/proposal-state";
  import { secondsLeft, stateAt } from "../lib/rules/preview";
  import {
    copyTargets,
    meantFor,
    proposalCard,
    showsProposedSql,
  } from "../lib/rules/proposal-view";
  import { useApp } from "../context";
  import type { ProposalTab } from "../lib/state/tabs.svelte";

  interface Props {
    tab: ProposalTab;
  }

  let { tab }: Props = $props();
  const app = useApp();
  const providerName = (id: string): string | undefined =>
    app.providers.list.find((provider) => provider.id === id)?.name;

  const proposal = $derived(app.proposals.list.find((p) => p.id === tab.proposalId) ?? null);
  const connection = $derived(app.connection(proposal?.target.connectionId));
  const state = $derived(proposal ? stateAt(proposal.state, app.clock.now) : undefined);
  const receipt = $derived(proposal ? receiptOf(proposal, app.proposals.receipts) : null);
  const secondsRemaining = $derived(secondsLeft(state, app.clock.now));
  const notice = $derived(
    connection ? proposalNotice(state, connection.name, !!proposal?.reverts) : null,
  );
  const removed = $derived(removedNotice(receipt !== null));
  const off = $derived(connection ? changesOff(connection) : null);
  const card = $derived(
    proposal && state
      ? proposalCard(state, receipt, { connection: connection !== null, project: !!app.project })
      : null,
  );
  const copied = new CopyFeedback();

  const run: Record<ReceiptAction, (id: ReceiptId) => Promise<void>> = {
    revert: (id) => app.proposals.revert(id),
    check: (id) => app.proposals.checkOutcome(id),
    markSaved: (id) => app.proposals.settle(id, true),
    markNotSaved: (id) => app.proposals.settle(id, false),
    forget: (id) => app.proposals.forget(id),
  };
  const receiptButtonsFor = (quiet: boolean): NoticeAction[] => {
    if (!receipt) return [];
    const { id } = receipt;
    const wait = app.proposals.working ? { disabled: true } : {};
    return receiptActions(receipt, app.clock.now, connection !== null)
      .filter((action) => QUIET_RECEIPT_ACTIONS.has(action) === quiet)
      .map((action) => ({
        label: RECEIPT_ACTION_LABELS[action],
        title: RECEIPT_ACTION_NOTES[action],
        onclick: () => void run[action](id),
        ...wait,
      }));
  };
  const receiptButtons = $derived(receiptButtonsFor(false));
  const quietReceiptButtons = $derived(receiptButtonsFor(true));
  const others = $derived(app.projectConnections.filter((c) => c.id !== connection?.id));
  const dumps = $derived(proposal && connection ? dumpsFor(proposal, connection, others) : []);
  const copies = $derived(
    proposal && connection ? copyTargets(proposal, receipt, others, dumps) : [],
  );
  const tests = $derived(proposal ? testsOf(proposal, app.proposals.list) : []);
  const testOf = $derived(proposal?.testOf ?? null);
  const meant = $derived(
    proposal
      ? meantFor(proposal, {
          proposal: (id) => app.proposals.find(id),
          connection: (id) => app.connection(id),
        })
      : undefined,
  );
</script>

<div class="proposal">
  {#if !proposal}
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
        Proposed by {actorLabel(proposal.actor, providerName)} on {connection?.name ??
          "a removed connection"} · {formatUtc(proposal.createdAt)}
      </p>
    </header>

    {#if testOf}
      <div class="row">
        <span class="hint">
          This is a test for {meant ?? "another change"}. It does not approve that change.
        </span>
        <button
          type="button"
          class="m-btn"
          onclick={() => void app.proposals.open(testOf.proposalId)}
        >
          Open the change
        </button>
      </div>
    {/if}

    {#if card === "removed"}
      <StateNotice tone={removed.tone} title={removed.title} body={removed.body} />
      {#if receipt}
        <StateNotice
          {...receiptCopy(receipt, receipt.target.database)}
          live="status"
          actions={[...receiptButtons, ...quietReceiptButtons]}
        />
      {/if}
    {:else if card === "review" && state?.kind === "previewed" && connection && app.project}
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
    {:else if card === "receipt" && receipt && connection}
      <ReceiptCard
        {receipt}
        environment={connection.environment}
        permission={connection.permission}
        connectionName={connection.name}
        snapshotAt={connection.snapshotAt ?? null}
        actions={receiptButtons}
        quietActions={quietReceiptButtons}
      />
    {:else if card === "notice" && notice}
      <StateNotice tone={notice.tone} title={notice.title} body={notice.body} live={notice.live} />
    {/if}

    {#if state?.kind === "conflict"}
      <RowChanges rows={state.rows} words={conflictWords(proposal)} label="Rows that differ" />
    {/if}

    {#if connection && state && cardOf(state, receipt) !== "review" && isReviewable(state)}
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
        {#if canDiscard(state)}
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

    {#if proposal.proposedSql && state && showsProposedSql(connection !== null, state)}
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
        dialect={connection?.dialect ?? null}
        label={receipt ? "SQL of this change" : "Proposed SQL, not run"}
      />
    {/if}

    {#if tests.length > 0}
      <h3>Tests</h3>
      <div class="row">
        {#each tests as test (test.id)}
          <button type="button" class="m-btn" onclick={() => void app.proposals.open(test.id)}>
            {app.connection(test.target.connectionId)?.name ?? "Connection removed"} · {changeStatus(
              test.state,
              receiptOf(test, app.proposals.receipts),
            )}
          </button>
        {/each}
      </div>
    {/if}

    {#if connection && dumps.length > 0}
      <div class="copy">
        {#each dumps as dump (dump.id)}
          <button
            type="button"
            class="m-btn"
            disabled={app.proposals.drafting}
            onclick={() => void app.proposals.testOnDump(proposal.id, dump.id)}
          >
            Test on {dump.name}
            <TargetBadge
              environment={dump.environment}
              permission={dump.permission}
              snapshotAt={dump.snapshotAt ?? null}
            />
          </button>
        {/each}
        <span class="hint">
          A test is reviewed and applied on the dump. {connection.name} stays as it is.
        </span>
      </div>
    {/if}

    {#if copies.length > 0}
      <div class="copy">
        {#each copies as other (other.id)}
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
    grid-template-columns: minmax(0, 1fr);
    overflow-wrap: anywhere;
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
