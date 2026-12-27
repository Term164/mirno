<script lang="ts">
  import { formatUtc } from "@mirno/views";
  import { useApp } from "../context";
  import { stateAt } from "../lib/rules/preview";
  import { changeStatus, receiptOf } from "../lib/rules/proposal-state";
  import ListEntry from "./ListEntry.svelte";

  const app = useApp();
  const newestFirst = $derived(
    [...app.proposals.list].sort((a, b) => Date.parse(b.createdAt) - Date.parse(a.createdAt)),
  );
</script>

{#if newestFirst.length === 0}
  <p class="mirno-empty">
    Proposed changes and their receipts appear here. Edit a cell in a result, or write a change and
    choose Review change.
  </p>
{:else}
  <ul class="mirno-list">
    {#each newestFirst as proposal (proposal.id)}
      <ListEntry
        title={proposal.title}
        meta="{changeStatus(
          stateAt(proposal.state, app.clock.now),
          receiptOf(proposal, app.proposals.receipts),
        )} · {app.connection(proposal.target.connectionId)?.name ?? 'Connection removed'}"
        hint={formatUtc(proposal.createdAt)}
        onOpen={() => void app.proposals.open(proposal.id)}
      />
    {/each}
  </ul>
{/if}
