<script lang="ts">
  import { ChevronDown, ChevronRight, Clock, Copy, Ellipsis } from "@lucide/svelte";
  import { defaults, type ReceiptId } from "@mirno/contracts";
  import {
    ChangedValues,
    ReceiptCard,
    RowChanges,
    SqlView,
    StateNotice,
    TargetBadge,
    changedRows,
    filledInSentence,
    formatUtc,
    inert,
    receiptCopy,
    type NoticeAction,
  } from "@mirno/views";
  import { DropdownMenu } from "bits-ui";
  import { CopyFeedback } from "../lib/clipboard.svelte";
  import { actorLabel } from "../lib/rules/grants";
  import { dumpsFor, testsOf } from "../lib/rules/dump-tests";
  import {
    QUIET_RECEIPT_ACTIONS,
    RECEIPT_ACTION_LABELS,
    RECEIPT_ACTION_NOTES,
    canDiscard,
    changeStatus,
    changesOff,
    conflictWords,
    isReviewable,
    proposalNotice,
    receiptActions,
    removedNotice,
    type ReceiptAction,
    receiptOf,
    waitsForReview,
  } from "../lib/rules/proposal-state";
  import { appear } from "../lib/motion";
  import { stateAt } from "../lib/rules/preview";
  import { copyTargets, meantFor } from "../lib/rules/proposal-view";
  import { useApp } from "../context";
  import { CHECK_IT } from "../lib/ask-about";
  import { canBeAsked } from "../lib/rules/provider";
  import type { ProposalTab } from "../lib/state/tabs.svelte";

  import AgentAnswer from "./AgentAnswer.svelte";
  import AgentAsk from "./AgentAsk.svelte";

  interface Props {
    tab: ProposalTab;
  }

  let { tab }: Props = $props();
  const app = useApp();
  const providerName = (id: string): string | undefined =>
    app.providers.list.find((provider) => provider.id === id)?.name;

  const proposal = $derived(app.proposals.list.find((p) => p.id === tab.proposalId) ?? null);
  const connection = $derived(app.connection(proposal?.target.connectionId));
  const current = $derived(proposal ? stateAt(proposal.state, app.clock.now) : undefined);
  const receipt = $derived(proposal ? receiptOf(proposal, app.proposals.receipts) : null);
  const notice = $derived(
    connection ? proposalNotice(current, connection.name, !!proposal?.reverts) : null,
  );
  const removed = $derived(removedNotice(receipt !== null));
  const off = $derived(connection ? changesOff(connection) : null);
  const copied = new CopyFeedback();
  /** The rows of the change, for as long as its preview is kept. */
  const plan = $derived(current?.kind === "previewed" ? current.plan : null);
  const filledIn = $derived(plan && filledInSentence(plan));
  /** Without its rows, only the SQL says what the change does. */
  let sqlChosen = $state<boolean | null>(null);
  const sqlShown = $derived(sqlChosen ?? plan === null);
  const byPerson = $derived(proposal?.actor.kind === "person");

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

<div class="proposal mirno-exact">
  <div class="page">
    {#if !proposal}
      <StateNotice
        tone="neutral"
        title="This proposal is not available"
        body="It may belong to another project or has been removed."
      />
    {:else}
      <!-- The name of the change is the title of the window, so it is not repeated here. -->
      <header>
        {#if plan}<h2>{changedRows(plan)}</h2>{/if}
        {#if proposal.intent && !byPerson}<p>{proposal.intent}</p>{/if}
        <p class="meta">
          Proposed by {actorLabel(proposal.actor, providerName)} · {formatUtc(proposal.createdAt)}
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

      {#if plan}
        <ChangedValues action={plan.action} rows={plan.rows} max={defaults.changeTab.rowsListed} />
        {#if filledIn}<p class="hint">{filledIn}</p>{/if}
        {#each plan.warnings as warning (warning)}
          <StateNotice tone="review" compact title={inert(warning)} />
        {/each}
      {/if}

      {#if !connection}
        <StateNotice tone={removed.tone} title={removed.title} body={removed.body} />
        {#if receipt}
          <StateNotice
            {...receiptCopy(receipt, receipt.target.database)}
            live="status"
            actions={[...receiptButtons, ...quietReceiptButtons]}
          />
        {/if}
      {:else if receipt}
        <div in:appear>
          <ReceiptCard
            {receipt}
            environment={connection.environment}
            permission={connection.permission}
            connectionName={connection.name}
            snapshotAt={connection.snapshotAt ?? null}
            actions={receiptButtons}
            quietActions={quietReceiptButtons}
          />
        </div>
      {:else if notice && current && waitsForReview(current)}
        <div class="waits" role="status" in:appear>
          <Clock size={16} aria-hidden="true" />
          <div>
            <p class="title">{notice.title}</p>
            {#if !plan}<p class="hint">{notice.body}</p>{/if}
          </div>
        </div>
      {:else if notice}
        <div in:appear>
          <StateNotice
            tone={notice.tone}
            title={notice.title}
            body={notice.body}
            live={notice.live}
          />
        </div>
      {/if}

      {#if current?.kind === "conflict" && current.rows.length > 0}
        <RowChanges rows={current.rows} words={conflictWords(proposal)} label="Rows that differ" />
      {/if}

      {#if off && current && isReviewable(current)}
        <StateNotice tone="review" compact title="Mirno cannot apply this change" body={off} />
      {/if}

      <div class="row">
        {#if connection && current && isReviewable(current)}
          {#if !off}
            <button
              type="button"
              class="m-btn primary"
              disabled={app.proposals.reviewing !== null}
              onclick={() => void app.proposals.openReview(proposal.id)}
            >
              Review change
            </button>
          {/if}
          {#each dumps as dump (dump.id)}
            <button
              type="button"
              class="m-btn"
              title="A test is reviewed and applied on the dump. {connection.name} stays as it is."
              disabled={app.proposals.drafting}
              onclick={() => void app.proposals.testOnDump(proposal.id, dump.id)}
            >
              Test on {dump.name}
            </button>
          {/each}
          {#if canDiscard(current)}
            <button
              type="button"
              class="m-btn"
              onclick={() => void app.proposals.discard(proposal.id)}
            >
              Discard
            </button>
          {/if}
        {/if}
        {#if copies.length > 0}
          <DropdownMenu.Root>
            <DropdownMenu.Trigger class="m-btn more" aria-label="More for this change">
              <Ellipsis size={16} aria-hidden="true" />
            </DropdownMenu.Trigger>
            <DropdownMenu.Portal>
              <DropdownMenu.Content
                class="mirno-menu"
                align="end"
                sideOffset={4}
                collisionPadding={8}
              >
                <DropdownMenu.Group>
                  <DropdownMenu.GroupHeading class="mirno-menu-heading">
                    Copy as a new draft. Nothing runs.
                  </DropdownMenu.GroupHeading>
                  {#each copies as other (other.id)}
                    <DropdownMenu.Item
                      class="mirno-menu-item"
                      onSelect={() => void app.proposals.copy(proposal.id, other.id)}
                    >
                      Copy to {other.name}
                      <TargetBadge
                        environment={other.environment}
                        permission={other.permission}
                        snapshotAt={other.snapshotAt ?? null}
                      />
                    </DropdownMenu.Item>
                  {/each}
                </DropdownMenu.Group>
              </DropdownMenu.Content>
            </DropdownMenu.Portal>
          </DropdownMenu.Root>
        {/if}
      </div>

      {#if tests.length > 0}
        <div class="row">
          <h3>Tests</h3>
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

      {#if proposal.proposedSql}
        <section class="sql" aria-label={receipt ? "SQL" : "Proposed SQL"}>
          <div class="sql-head">
            <button
              type="button"
              class="m-btn quiet"
              aria-expanded={sqlShown}
              onclick={() => (sqlChosen = !sqlShown)}
            >
              {#if sqlShown}<ChevronDown size={14} aria-hidden="true" />{:else}<ChevronRight
                  size={14}
                  aria-hidden="true"
                />{/if}
              {receipt ? "SQL" : "Proposed SQL"}
            </button>
            {#if copied.refused}<span class="hint">The clipboard is not available.</span>{/if}
            <button
              type="button"
              class="m-btn quiet"
              onclick={() => void copied.copy(proposal.proposedSql, true, "SQL copied")}
            >
              <Copy size={14} aria-hidden="true" />
              {copied.copied ? "Copied" : "Copy SQL"}
            </button>
          </div>
          {#if sqlShown}
            <SqlView
              sql={proposal.proposedSql}
              dialect={connection?.dialect ?? null}
              label={receipt ? "SQL of this change" : "Proposed SQL, not run"}
            />
          {/if}
        </section>
      {/if}

      <!-- Below everything else, so an answer that grows never moves the buttons above it. -->
      {#if connection && !receipt && canBeAsked(app.providers.selected)}
        <AgentAnswer ask={tab.ask} label="About this change" doing="is reading the change" />
        <AgentAsk
          ask={tab.ask}
          title="Ask the agent about this change"
          ideas={[CHECK_IT]}
          field={{ label: "Ask about this change", placeholder: "Or ask in your own words" }}
          goesAlong="The SQL of the change and the values in it go along. Its answer decides nothing."
          question={(text) => ({
            connectionId: connection.id,
            text,
            about: { kind: "change", proposalId: proposal.id },
          })}
        />
      {/if}
    {/if}
  </div>
</div>

<style>
  .proposal {
    height: 100%;
    overflow: auto;
  }
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    gap: 20px;
    max-width: 640px;
    margin: 0 auto;
    padding: 40px 24px;
    overflow-wrap: anywhere;
  }
  h2 {
    margin-bottom: 4px;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
  }
  h3 {
    font-size: var(--mirno-text-ui);
  }
  .meta,
  .hint {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .meta {
    margin-top: 4px;
  }
  .waits {
    display: flex;
    gap: 8px;
  }
  .waits :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--mirno-review);
  }
  .title {
    font-weight: 600;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .row:empty {
    display: none;
  }
  .row :global(.more) {
    margin-left: auto;
  }
  .sql {
    padding-top: 12px;
    border-top: 1px solid var(--mirno-rule);
  }
  .sql-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin: 0 -12px;
  }
</style>
