<script lang="ts">
  import type { Environment, Permission, Receipt } from "@mirno/contracts";
  import { receiptCopy } from "../format/receipt";
  import { recoverySentence } from "../format/review";
  import { placeLabel } from "../format/target";
  import { formatUtc } from "../format/time";
  import type { NoticeAction } from "./notice";
  import StateNotice from "./StateNotice.svelte";
  import TargetBadge from "./TargetBadge.svelte";

  interface Props {
    receipt: Receipt;
    environment: Environment;
    permission: Permission;
    connectionName: string;
    /** RFC 3339 time a dump was taken, so the receipt names the same dump as the rest of the window. */
    snapshotAt?: string | null;
    /** What a person can do with this receipt. */
    actions?: NoticeAction[];
    /** What is rarely wanted and cannot be undone. It is offered below, in a quieter place. */
    quietActions?: NoticeAction[];
  }

  let {
    receipt,
    environment,
    permission,
    connectionName,
    snapshotAt = null,
    actions = [],
    quietActions = [],
  }: Props = $props();

  const copy = $derived(receiptCopy(receipt, placeLabel(environment, connectionName)));
</script>

<section class="receipt mirno-exact" aria-label="Receipt: {receipt.title}">
  <header>
    <h2>{receipt.title}</h2>
    <TargetBadge {environment} {permission} {snapshotAt} name={connectionName} showName whereOnly />
  </header>
  <StateNotice tone={copy.tone} title={copy.title} body={copy.body} live="status" {actions} />
  {#if receipt.state === "committed"}
    <p class="recovery">
      {#if receipt.revertedBy}
        This change was reverted. The revert has a receipt of its own.
      {:else}
        {recoverySentence(receipt.recovery)}
      {/if}
      {#if receipt.recoveryExpiresAt && receipt.recovery.kind === "revert" && !receipt.revertedBy}
        Available until {formatUtc(receipt.recoveryExpiresAt)}.
      {/if}
    </p>
  {/if}
  {#if quietActions.length > 0}
    <p class="quiet">
      {#each quietActions as action (action.label)}
        <button
          type="button"
          disabled={action.disabled}
          title={action.reason ?? action.title}
          onclick={action.onclick}
        >
          {action.label}
        </button>
      {/each}
    </p>
  {/if}
</section>

<style>
  .receipt {
    display: grid;
    gap: var(--mirno-space-3);
    padding: var(--mirno-space-4);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-panel);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--mirno-space-3);
  }
  h2 {
    margin: 0;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
  }
  .recovery {
    margin: 0;
    color: var(--mirno-muted);
  }
  .quiet {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mirno-space-3);
    margin: 0;
  }
  .quiet button {
    min-height: var(--mirno-hit);
    padding: 0;
    border: 0;
    background: none;
    color: var(--mirno-muted);
    font: inherit;
    font-size: var(--mirno-text-meta);
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
  }
  .quiet button:hover:not(:disabled) {
    color: var(--mirno-ink);
  }
  .quiet button:disabled {
    cursor: not-allowed;
    text-decoration: none;
  }
  .quiet button:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
</style>
