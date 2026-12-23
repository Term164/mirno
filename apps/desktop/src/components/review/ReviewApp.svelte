<script lang="ts">
  import {
    defaults,
    type ConnectionId,
    type ProposalId,
    type ReviewTransport,
  } from "@mirno/contracts";
  import {
    ChangeReviewCard,
    ReceiptCard,
    RowChanges,
    SqlView,
    StateNotice,
    TargetBadge,
    type NoticeAction,
  } from "@mirno/views";
  import { onDestroy, onMount, untrack } from "svelte";
  import { ReviewState } from "../../lib/review/state.svelte";
  import { testCopy } from "../../lib/rules/test-copy";
  import { conflictWords, proposalNotice } from "../../lib/rules/proposal-state";
  import { closeThisWindow } from "../../lib/window-close";

  interface Props {
    transport: ReviewTransport | null;
    startupError: Error | null;
    proposalId: ProposalId | null;
    /** Shows another proposal in this window. */
    show: (proposalId: ProposalId) => void;
  }

  let { transport, startupError, proposalId, show }: Props = $props();

  // Neither changes for the life of the window: another proposal loads the page again.
  const review = untrack(() =>
    transport && proposalId ? new ReviewState(transport, proposalId) : null,
  );
  let closeHint = $state(false);

  const subject = $derived(review?.subject ?? null);
  const proposal = $derived(subject?.proposal ?? null);
  const connection = $derived(subject?.connection ?? null);
  const current = $derived(proposal?.state ?? null);
  const secondsRemaining = $derived(review?.secondsRemaining ?? null);
  /** A preview whose time is over cannot be approved, whether or not the service was asked. */
  const shown = $derived(
    current?.kind === "previewed" && secondsRemaining === 0
      ? ({ kind: "expired" } as const)
      : current,
  );
  const notice = $derived(shown ? proposalNotice(shown, connection?.name ?? "") : null);

  const tests = $derived(
    (subject?.dumps ?? []).map((dump) => ({
      label: `Test on ${dump.name}`,
      onclick: () => void testOn(dump.id),
    })),
  );

  /** What came of the tests, as evidence next to the change. */
  const found = $derived(
    (subject?.tests ?? []).map((test) => ({ id: test.proposal.id, copy: testCopy(test) })),
  );

  const refreshLabel = $derived.by(() => {
    switch (shown?.kind) {
      case "draft":
        return "Show the rows";
      case "expired":
      case "conflict":
        return "Refresh preview";
      case "ineligible":
      case "failed":
        return "Try again";
      default:
        return null;
    }
  });
  const actions = $derived.by((): NoticeAction[] => {
    if (!review || !refreshLabel) return [];
    const wait = review.busy ? { disabled: true, reason: "Reading the current values." } : {};
    return [{ label: refreshLabel, onclick: () => void review.preview(), ...wait }];
  });

  $effect(() => {
    document.title = `Review change · ${defaults.product.name}`;
  });

  function backToChange(): void {
    if (proposal?.testOf) show(proposal.testOf.proposalId);
  }

  async function testOn(connectionId: ConnectionId): Promise<void> {
    const test = await review?.testOnDump(connectionId);
    if (test) show(test);
  }

  function close(): void {
    void closeThisWindow().catch(() => undefined);
    // A window the host or the browser did not close stays. Say so instead of doing nothing.
    setTimeout(() => {
      if (document.visibilityState !== "hidden") closeHint = true;
    }, defaults.setupWindow.closeHintDelayMs);
  }

  function onKeyDown(event: KeyboardEvent): void {
    if (event.key !== "Escape" || event.defaultPrevented || review?.busy === "askApproval") return;
    event.preventDefault();
    close();
  }

  onMount(() => void review?.load());
  onDestroy(() => review?.dispose());
</script>

<svelte:window onkeydown={onKeyDown} />

{#snippet problems()}
  {#if closeHint}
    <StateNotice tone="neutral" compact title="Close this window with its own close button." />
  {/if}
  {#if subject?.meantFor}
    <StateNotice
      tone="neutral"
      compact
      title="This is a test for {subject.meantFor}"
      body={`It changes ${subject.connection.name} only. ${subject.meantFor} needs its own review afterwards.`}
      actions={[{ label: `Back to ${subject.meantFor}`, onclick: backToChange }]}
    />
  {/if}
  {#if review && !review.linkUp}
    <StateNotice
      tone="production"
      compact
      title="No connection to Mirno's service"
      body="Look at the change again in Mirno before you decide what happened."
      live="alert"
    />
  {/if}
  {#if review?.failure}
    <StateNotice tone="production" compact title={review.failure.message} live="alert" />
  {/if}
  {#if review?.declined}
    <StateNotice
      tone="neutral"
      compact
      title="You did not approve. No changes have been made."
      live="status"
    />
  {/if}
{/snippet}

{#snippet evidence()}
  {#each found as { id, copy } (id)}
    <StateNotice
      tone={copy.tone}
      compact
      title={copy.title}
      body={copy.body}
      actions={[{ label: "Open the test", onclick: () => show(id) }]}
    />
  {/each}
{/snippet}

<main class="mirno-view review">
  {#if !review}
    <div class="page">
      <StateNotice
        tone="production"
        title="This review cannot be shown"
        body={startupError?.message ?? "Open the review again from Mirno."}
        live="alert"
      />
    </div>
  {:else if !subject || !proposal || !connection || !shown}
    <div class="page">
      {#if review.busy}
        <p role="status" class="muted">Loading the change.</p>
      {:else}
        {@render problems()}
        <div class="buttons">
          <button type="button" class="m-btn" onclick={close}>Close</button>
          <button type="button" class="m-btn" onclick={() => void review.load()}>Load again</button>
        </div>
      {/if}
    </div>
  {:else if shown.kind === "previewed"}
    <div class="problems">{@render problems()}</div>
    <div class="card">
      <!-- A new preview is a new card, so the focus is on Cancel again. -->
      {#key shown.previewId}
        <ChangeReviewCard
          projectName={subject.projectName}
          environment={connection.environment}
          connectionName={connection.name}
          endpoint={connection.endpoint}
          database={proposal.target.database}
          server={shown.server}
          dialect={connection.dialect}
          plan={shown.plan}
          recovery={shown.recovery}
          {secondsRemaining}
          review={{
            mode: "ask",
            waiting: review.busy === "askApproval",
            busy: review.busy !== null,
            tests,
            onAsk: () => {
              if (current?.kind === "previewed") void review.askApproval(current.previewId);
            },
          }}
          {evidence}
          onCancel={close}
        />
      {/key}
    </div>
  {:else}
    <div class="page">
      <!-- The receipt has the name and the target on its own card. -->
      <header class={{ "mirno-sr-only": subject.receipt !== null }}>
        <h1>{proposal.title}</h1>
        <p class="muted">
          <TargetBadge
            environment={connection.environment}
            permission={connection.permission}
            name={connection.name}
          />
        </p>
      </header>
      {@render problems()}
      {#if subject.receipt}
        <ReceiptCard
          receipt={subject.receipt}
          environment={connection.environment}
          permission={connection.permission}
          connectionName={connection.name}
        />
        <p class="muted">The receipt stays with the change in Mirno.</p>
      {:else if review.busy === "preview"}
        <p role="status" class="muted">Reading the rows this change would touch.</p>
      {:else if notice}
        <StateNotice
          tone={notice.tone}
          title={notice.title}
          body={notice.body}
          live={notice.live}
          {actions}
        />
      {/if}
      {#if shown.kind === "conflict" && review.busy !== "preview"}
        <RowChanges rows={shown.rows} words={conflictWords(proposal)} label="Rows that differ" />
      {/if}
      {#if !subject.receipt}{@render evidence()}{/if}
      {#if proposal.proposedSql && !subject.receipt}
        <SqlView sql={proposal.proposedSql} dialect={connection.dialect} label="Proposed SQL" />
      {/if}
      <div class="buttons">
        <button type="button" class="m-btn" onclick={close}>Close</button>
        {#each tests as test (test.label)}
          <button
            type="button"
            class="m-btn"
            disabled={review.busy !== null}
            onclick={test.onclick}
          >
            {test.label}
          </button>
        {/each}
      </div>
    </div>
  {/if}
</main>

<style>
  .review {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--mirno-surface);
  }
  .problems:empty {
    display: none;
  }
  .problems {
    display: grid;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-3) var(--mirno-space-5) 0;
  }
  .card {
    flex: 1;
    min-height: 0;
  }
  .page {
    display: grid;
    gap: var(--mirno-space-4);
    align-content: start;
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: var(--mirno-space-5);
  }
  h1 {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
  }
  .muted {
    color: var(--mirno-muted);
  }
  .buttons {
    display: flex;
    gap: var(--mirno-space-2);
  }
</style>
