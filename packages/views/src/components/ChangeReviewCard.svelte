<script lang="ts">
  import type { ChangePlan, Environment, Permission, RecoveryCoverage } from "@mirno/contracts";
  import { onMount } from "svelte";
  import { displayCell } from "../format/cell";
  import { formatCountdown } from "../format/time";
  import {
    approveLabel,
    recoverySentence,
    reviewCell,
    reviewColumns,
    reviewHeading,
  } from "../format/review";
  import { environmentLabel } from "../format/target";
  import TargetBadge from "./TargetBadge.svelte";
  import SqlView from "./SqlView.svelte";
  import StateNotice from "./StateNotice.svelte";

  interface Props {
    projectName: string;
    environment: Environment;
    permission: Permission;
    database: string;
    dialect: "sqlite" | "postgres" | "mysql";
    plan: ChangePlan;
    recovery: RecoveryCoverage;
    /** Seconds until the preview expires. Null when unknown. */
    secondsRemaining: number | null;
    expired?: boolean;
    /**
     * "approve" is the trusted review. "inspect" shows the same facts without an approve button,
     * for windows that cannot authorize anything.
     */
    mode?: "approve" | "inspect";
    cancelLabel?: string;
    /** Test on a dump is offered only when a dump of this target exists. */
    canTestOnDump?: boolean;
    testOnDumpReason?: string | undefined;
    onCancel: () => void;
    onTestOnDump?: () => void;
    onApprove?: () => void;
    onRefresh?: () => void;
    onOpenReview?: () => void;
  }

  let {
    projectName,
    environment,
    permission,
    database,
    dialect,
    plan,
    recovery,
    secondsRemaining,
    expired = false,
    mode = "approve",
    cancelLabel = "Cancel",
    canTestOnDump = false,
    testOnDumpReason,
    onCancel,
    onTestOnDump,
    onApprove,
    onRefresh,
    onOpenReview,
  }: Props = $props();

  let cancelButton: HTMLButtonElement;
  let sqlOpen = $state(false);

  const envText = $derived(environmentLabel(environment));
  const heading = $derived(reviewHeading(plan, envText));
  const columns = $derived(reviewColumns(plan));
  const dangerous = $derived(environment === "production" || environment === "unclassified");

  // Default focus is Cancel. A shortcut for running a query never approves a change.
  onMount(() => cancelButton.focus());
</script>

<section
  class="card"
  aria-labelledby="review-heading"
  data-tone={dangerous ? "production" : "accent"}
>
  <p class="crumbs">
    <span class="env">{envText}</span><span aria-hidden="true">/</span><span>
      {projectName}
    </span><span aria-hidden="true">/</span>
    <span>{plan.table.schema}</span><span aria-hidden="true">/</span><span>{plan.table.name}</span>
  </p>
  <h2 id="review-heading">{heading}</h2>
  <div class="subline">
    <p class="nowrite">No changes have been made.</p>
    <button type="button" class="link" aria-expanded={sqlOpen} onclick={() => (sqlOpen = !sqlOpen)}>
      View SQL and bindings
    </button>
  </div>
  <p class="meta">
    <TargetBadge {environment} {permission} variant="text" /> <span aria-hidden="true">/</span>
    <span>Database {database}</span>
  </p>

  {#if sqlOpen}
    <div class="sql">
      <SqlView sql={plan.sql} {dialect} label="Proposed SQL" />
      {#if plan.bindings.length > 0}
        <table class="bindings">
          <caption>Bindings</caption>
          <tbody>
            {#each plan.bindings as binding, index (index)}
              <tr>
                <th scope="row">{binding.column}</th>
                {const shown = $derived(displayCell(binding.value))}
                <td>
                  {shown.text}{#if shown.truncated && shown.description}<span class="cut">
                      {shown.description}
                    </span>{/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
  {/if}

  <div class="table-wrap">
    <table class="rows">
      <thead>
        <tr>
          {#each columns as column (column.id)}
            <th scope="col">{column.header}</th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each plan.rows as row, index (index)}
          <tr>
            {#each columns as column (column.id)}
              {const cell = $derived(reviewCell(row, column))}
              {const shown = $derived(cell ? displayCell(cell) : null)}
              <td class={[column.role, shown?.kind === "null" && "null"]}>
                {shown?.text ?? ""}{#if shown?.truncated && shown.description}<span class="cut">
                    {shown.description}
                  </span>{/if}
              </td>
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>

  {#if plan.warnings.length > 0}
    <div class="warnings">
      {#each plan.warnings as warning (warning)}
        <StateNotice tone="review" title={warning} compact />
      {/each}
    </div>
  {/if}

  <p class="recovery">{recoverySentence(recovery)}</p>

  {#if expired}
    <StateNotice
      tone="review"
      title="This preview expired. Fetch current values before approving."
      live="status"
      compact
      actions={onRefresh ? [{ label: "Refresh preview", onclick: onRefresh }] : []}
    />
  {:else if secondsRemaining !== null}
    <p class="expiry" role="timer" aria-live="off">
      Preview expires in {formatCountdown(secondsRemaining)}
    </p>
  {/if}

  {#if mode === "inspect"}
    <p class="inspect-note">
      Approval happens only in the Mirno review window. Nothing here can approve this change.
    </p>
  {/if}

  <div class="actions">
    <button bind:this={cancelButton} type="button" class="btn cancel" onclick={onCancel}>
      {cancelLabel}
    </button>
    <span class="spacer"></span>
    {#if mode === "approve"}
      {#if onTestOnDump}
        <button
          type="button"
          class="btn secondary"
          disabled={!canTestOnDump}
          title={canTestOnDump ? undefined : testOnDumpReason}
          onclick={onTestOnDump}
        >
          Test on dump
        </button>
      {/if}
      <button type="button" class="btn final" disabled={expired || !onApprove} onclick={onApprove}>
        {approveLabel(plan)}
      </button>
    {:else if onOpenReview}
      <button type="button" class="btn final" disabled={expired} onclick={onOpenReview}>
        Open review window
      </button>
    {/if}
  </div>
  {#if mode === "approve" && onTestOnDump && !canTestOnDump && testOnDumpReason}
    <p class="reason">Test on dump is unavailable. {testOnDumpReason}</p>
  {/if}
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
  .crumbs {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--mirno-space-3);
    margin: 0;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-ui);
    text-transform: uppercase;
    color: var(--mirno-muted);
  }
  .crumbs .env {
    color: var(--tone);
    font-weight: 600;
  }
  h2 {
    margin: var(--mirno-space-3) 0 var(--mirno-space-1);
    font-family: var(--mirno-font-display);
    font-weight: 700;
    font-size: 26px;
    line-height: 32px;
    letter-spacing: var(--mirno-tracking-section);
  }
  .subline {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: var(--mirno-space-3);
  }
  .nowrite {
    margin: 0;
    font-size: var(--mirno-text-chat);
    color: var(--mirno-muted);
  }
  .meta {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    margin: var(--mirno-space-1) 0 var(--mirno-space-3);
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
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
  .bindings {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
    border-top: 1px solid var(--mirno-rule);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  .bindings caption {
    text-align: left;
    padding: 4px 12px;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-sans);
  }
  .bindings th,
  .bindings td {
    padding: 2px 12px;
    text-align: left;
    vertical-align: top;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .table-wrap {
    border-radius: var(--mirno-radius-control);
  }
  .rows {
    width: 100%;
    table-layout: fixed;
    overflow-wrap: anywhere;
    border-collapse: collapse;
  }
  .rows th {
    padding: var(--mirno-space-2) var(--mirno-space-3);
    background: var(--mirno-header-fill);
    color: var(--mirno-muted);
    font-weight: 600;
    text-align: left;
    vertical-align: bottom;
    white-space: pre-wrap;
  }
  .rows td {
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-bottom: 1px solid var(--mirno-rule);
    font-family: var(--mirno-font-mono);
    vertical-align: top;
    white-space: pre-wrap;
  }
  .cut {
    display: block;
    color: var(--mirno-review);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .rows td.after {
    font-weight: 700;
  }
  .rows td.null {
    font-style: italic;
    color: var(--mirno-muted);
  }
  .warnings {
    display: grid;
    gap: var(--mirno-space-2);
    margin-top: var(--mirno-space-3);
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
  .inspect-note {
    margin: 0 0 var(--mirno-space-2);
    color: var(--mirno-muted);
  }
  .reason {
    margin: var(--mirno-space-2) 0 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .actions {
    display: flex;
    align-items: center;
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
  .secondary {
    background: var(--mirno-header-fill);
    color: var(--mirno-ink);
    border-color: var(--mirno-rule);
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
