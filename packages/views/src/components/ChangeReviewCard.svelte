<script lang="ts">
  import type { ChangePlan, Dialect, Environment, RecoveryCoverage } from "@mirno/contracts";
  import { onMount, type Snippet } from "svelte";
  import { inert } from "../format/inert";
  import { formatCountdown } from "../format/time";
  import { approveLabel, recoverySentence, reviewHeading, reviewTone } from "../format/review";
  import { environmentLabel, environmentTone, placeLabel } from "../format/target";
  import type { ReviewMode } from "./review";
  import RowChanges from "./RowChanges.svelte";
  import SqlView from "./SqlView.svelte";
  import StateNotice from "./StateNotice.svelte";
  import TargetIcon from "./TargetIcon.svelte";

  interface Props {
    projectName: string;
    environment: Environment;
    connectionName: string;
    endpoint: string;
    database: string;
    /** The engine and its version, as the preview found it. */
    server: string;
    dialect: Dialect;
    plan: ChangePlan;
    recovery: RecoveryCoverage;
    /** Seconds until the preview expires. Null when unknown. */
    secondsRemaining: number | null;
    review: ReviewMode;
    /** What is known about the change from elsewhere, shown under its rows. */
    evidence?: Snippet;
    cancelLabel?: string;
    onCancel: () => void;
  }

  let {
    projectName,
    environment,
    connectionName,
    endpoint,
    database,
    server,
    dialect,
    plan,
    recovery,
    secondsRemaining,
    review,
    evidence,
    cancelLabel = "Cancel",
    onCancel,
  }: Props = $props();

  let cancelButton: HTMLButtonElement;
  let sqlOpen = $state(false);

  const envText = $derived(environmentLabel(environment));
  const heading = $derived(reviewHeading(plan, placeLabel(environment, connectionName)));
  const tone = $derived(reviewTone(environment));
  const locked = $derived(review.mode === "ask" && (review.waiting || review.busy === true));

  // Default focus is Cancel. A shortcut for running a query never approves a change.
  onMount(() => cancelButton.focus());
</script>

<section class="card" aria-labelledby="review-heading" data-tone={tone} data-mode={review.mode}>
  <header class="target">
    <p class="crumbs">
      <!-- The target reads here as it does everywhere else: its own icon and its own colour. -->
      <span class="env" data-target-tone={environmentTone(environment)}>
        <TargetIcon {environment} size={14} />
        {envText}
      </span><span aria-hidden="true">/</span><span>
        {projectName}
      </span><span aria-hidden="true">/</span>
      <span>{inert(plan.table.schema)}</span><span aria-hidden="true">/</span><span>
        {inert(plan.table.name)}
      </span>
    </p>
    <h2 id="review-heading">{heading}</h2>
    <p class="nowrite">No changes have been made.</p>
  </header>

  <div class="body">
    <dl class="facts">
      <div>
        <dt>Connection</dt>
        <dd>{connectionName}</dd>
      </div>
      <div>
        <dt>Endpoint</dt>
        <dd>{endpoint}</dd>
      </div>
      <div>
        <dt>Database</dt>
        <dd>{database}</dd>
      </div>
      <div>
        <dt>Server</dt>
        <dd>{server}</dd>
      </div>
    </dl>

    <RowChanges
      rows={plan.rows}
      words={{ before: "Current", after: "Proposed" }}
      label="Rows that would change"
    />

    {#if plan.warnings.length > 0}
      <div class="warnings">
        {#each plan.warnings as warning (warning)}
          <StateNotice tone="review" title={warning} compact />
        {/each}
      </div>
    {/if}

    {#if evidence}<div class="evidence">{@render evidence()}</div>{/if}

    <button type="button" class="link" aria-expanded={sqlOpen} onclick={() => (sqlOpen = !sqlOpen)}>
      {sqlOpen ? "Hide SQL" : "View SQL"}
    </button>
    {#if sqlOpen}
      <div class="sql">
        <SqlView sql={plan.sql} {dialect} label="SQL that would run" />
        <p>
          Runs once for each row. The values are the proposed ones of that row, then its key, in the
          order of the table above.
        </p>
      </div>
    {/if}

    <p class="recovery">{recoverySentence(recovery)}</p>
  </div>

  <footer>
    {#if secondsRemaining !== null}
      <p class="expiry" role="timer" aria-live="off">
        Preview expires in {formatCountdown(secondsRemaining)}
      </p>
    {/if}
    <p class="note" role="status">
      {#if review.mode === "inspect"}
        Approval happens only in the Mirno review window. Nothing here can approve this change.
      {:else if review.waiting}
        Waiting for your answer in the system dialog.
      {:else}
        A system dialog asks once more. Only that dialog approves.
      {/if}
    </p>
    <div class="actions">
      <button bind:this={cancelButton} type="button" class="btn cancel" onclick={onCancel}>
        {cancelLabel}
      </button>
      <span class="spacer"></span>
      {#if review.mode === "ask"}
        {#each review.tests ?? [] as test (test.label)}
          <button type="button" class="btn test" disabled={locked} onclick={test.onclick}>
            {test.label}
          </button>
        {/each}
        <button
          type="button"
          class="btn final"
          disabled={locked || secondsRemaining === 0}
          onclick={review.onAsk}
        >
          {approveLabel(plan.rows.length)}
        </button>
      {:else if review.onOpenReview}
        <button type="button" class="btn final" onclick={review.onOpenReview}>
          Open review window
        </button>
      {/if}
    </div>
  </footer>
</section>

<style>
  .card {
    --tone: var(--mirno-accent);
    box-sizing: border-box;
    padding: var(--mirno-space-5);
    border-radius: var(--mirno-radius-frame);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    border: 1px solid var(--mirno-rule);
    max-width: 760px;
  }
  .card[data-tone="production"] {
    --tone: var(--mirno-production);
  }
  /* In a window of its own the target and the actions stay in sight while the rows scroll. */
  .card[data-mode="ask"] {
    display: flex;
    flex-direction: column;
    height: 100%;
    max-width: none;
    padding: 0;
    border: 0;
    border-radius: 0;
  }
  .card[data-mode="ask"] > * {
    padding: var(--mirno-space-4) var(--mirno-space-5);
  }
  .card[data-mode="ask"] > .target {
    border-bottom: 1px solid var(--mirno-rule);
  }
  .card[data-mode="ask"] > .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding-block: 0 var(--mirno-space-3);
  }
  .card[data-mode="ask"] > footer {
    border-top: 1px solid var(--mirno-rule);
  }
  .crumbs {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--mirno-space-3);
    margin: 0;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-ui);
    text-transform: uppercase;
    overflow-wrap: anywhere;
    color: var(--mirno-muted);
  }
  .crumbs .env {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--mirno-accent);
    font-weight: 600;
  }
  .crumbs .env[data-target-tone="info"] {
    color: var(--mirno-info);
  }
  .crumbs .env[data-target-tone="review"] {
    color: var(--mirno-review);
  }
  .crumbs .env[data-target-tone="production"] {
    color: var(--mirno-production);
  }
  h2 {
    margin: var(--mirno-space-3) 0 var(--mirno-space-1);
    font-family: var(--mirno-font-display);
    font-weight: 700;
    font-size: 26px;
    line-height: 32px;
    letter-spacing: var(--mirno-tracking-section);
  }
  .nowrite {
    margin: 0;
    font-size: var(--mirno-text-chat);
    color: var(--mirno-muted);
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mirno-space-1) var(--mirno-space-4);
    margin: var(--mirno-space-3) 0;
    font-size: var(--mirno-text-meta);
  }
  .facts div {
    display: flex;
    gap: var(--mirno-space-2);
  }
  .facts dt {
    color: var(--mirno-muted);
  }
  .facts dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .link {
    min-height: var(--mirno-hit);
    padding: 0 4px;
    border: 0;
    background: none;
    color: var(--mirno-accent);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
    border-radius: var(--mirno-radius-control);
  }
  .link:hover {
    text-decoration: underline;
  }
  .sql {
    margin-bottom: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-canvas);
  }
  .sql p {
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-top: 1px solid var(--mirno-rule);
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .warnings,
  .evidence {
    display: grid;
    gap: var(--mirno-space-2);
    margin-top: var(--mirno-space-3);
  }
  .evidence {
    margin-bottom: var(--mirno-space-2);
  }
  .recovery {
    margin: var(--mirno-space-4) 0 var(--mirno-space-2);
    font-size: var(--mirno-text-chat);
  }
  .expiry {
    margin: 0 0 var(--mirno-space-2);
    font-family: var(--mirno-font-mono);
    color: var(--mirno-review);
  }
  .note {
    margin: 0 0 var(--mirno-space-2);
    color: var(--mirno-muted);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    /* In a narrow window the approval goes to a line of its own and stays on its side. */
    justify-content: flex-end;
    gap: var(--mirno-space-3);
    margin-top: var(--mirno-space-4);
  }
  .spacer {
    flex: 1;
  }
  .btn {
    min-height: 32px;
    padding: 0 var(--mirno-space-4);
    border: 1px solid transparent;
    border-radius: var(--mirno-radius-control);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
    transition: filter var(--mirno-duration-hover);
  }
  .btn:disabled {
    cursor: not-allowed;
    opacity: 0.55;
  }
  .btn:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 2px;
  }
  .cancel {
    background: var(--mirno-selected);
    color: var(--mirno-accent);
  }
  .test {
    border-color: var(--mirno-edge);
    background: var(--mirno-surface);
    color: var(--mirno-accent);
  }
  .final {
    background: var(--tone);
    color: var(--mirno-on-accent);
  }
  .card[data-tone="production"] .final {
    color: var(--mirno-on-production);
  }
  .btn:hover:not(:disabled) {
    filter: brightness(0.96);
  }
</style>
