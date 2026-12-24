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
    /** What a person can do with this receipt. */
    actions?: NoticeAction[];
  }

  let { receipt, environment, permission, connectionName, actions = [] }: Props = $props();

  const copy = $derived(receiptCopy(receipt, placeLabel(environment, connectionName)));
</script>

<section class="receipt" aria-label="Receipt: {receipt.title}">
  <header>
    <h2>{receipt.title}</h2>
    <TargetBadge {environment} {permission} name={connectionName} />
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
    max-width: 560px;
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
</style>
