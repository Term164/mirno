<script lang="ts">
  import { Pencil } from "@lucide/svelte";
  import { editedText } from "@mirno/views";
  import { useApp } from "../context";
  import type { ResultSet } from "../lib/state/results.svelte";

  interface Props {
    result: ResultSet;
  }

  let { result }: Props = $props();
  const app = useApp();
  const edits = $derived(result.edits);
</script>

{#if edits.count > 0}
  <div class="bar edited" role="group" aria-label="Edited cells">
    <p>
      <Pencil size={14} aria-hidden="true" />
      <strong>{editedText(edits.count, edits.rowCount)}.</strong>
      Nothing is saved.
    </p>
    {#if result.editError}
      <p class="problem" role="alert">{result.editError.message}</p>
    {/if}
    <span class="buttons">
      <button
        type="button"
        class="m-btn"
        disabled={result.proposing}
        onclick={() => result.discardEdits()}
      >
        Discard edits
      </button>
      <button
        type="button"
        class="m-btn accent"
        disabled={result.proposing}
        title="Keeps the edits as one draft to review. Nothing runs."
        onclick={() => void app.proposals.proposeEdits(result)}
      >
        Propose change
      </button>
    </span>
  </div>
{:else if result.editing?.kind === "editable"}
  <p class="bar hint">
    Double-click a cell or press F2 to edit it. A review comes before any save.
  </p>
{/if}

<style>
  .bar {
    flex: none;
    margin: 0 8px;
    padding: var(--mirno-space-1) var(--mirno-space-3);
    border-top: 1px solid var(--mirno-rule);
    font-size: var(--mirno-text-meta);
  }
  .hint {
    color: var(--mirno-muted);
  }
  .edited {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-1) var(--mirno-space-4);
    border-top: 3px solid var(--mirno-review);
    background: var(--mirno-review-wash);
    font-size: var(--mirno-text-ui);
  }
  .edited p {
    margin: 0;
  }
  .edited p:first-child {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .problem {
    flex: 1 1 24ch;
    color: var(--mirno-production);
  }
  .buttons {
    display: inline-flex;
    gap: var(--mirno-space-2);
    margin-left: auto;
  }
</style>
