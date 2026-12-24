<script lang="ts">
  import { formatUtc } from "@mirno/views";
  import { useApp } from "../context";
  import { stateAt } from "../lib/rules/preview";
  import { changeStatus, receiptOf } from "../lib/rules/proposal-state";

  const app = useApp();
  const newestFirst = $derived(
    [...app.proposals.list].sort((a, b) => Date.parse(b.createdAt) - Date.parse(a.createdAt)),
  );
</script>

{#if newestFirst.length === 0}
  <p class="empty">
    Proposed changes and their receipts appear here. Edit a cell in a result, or write an UPDATE and
    choose Review change.
  </p>
{:else}
  <ul>
    {#each newestFirst as proposal (proposal.id)}
      <li>
        <button
          type="button"
          title={formatUtc(proposal.createdAt)}
          onclick={() => void app.proposals.open(proposal.id)}
        >
          <span class="title">{proposal.title}</span>
          <span class="meta">
            {changeStatus(
              stateAt(proposal.state, app.clock.now),
              receiptOf(proposal, app.proposals.receipts),
            )} ·
            {app.connection(proposal.target.connectionId)?.name ?? "Connection removed"}
          </span>
        </button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  button {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    width: 100%;
    padding: 4px 8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    text-align: left;
  }
  button:hover {
    background: var(--mirno-hover);
  }
  .title {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .empty {
    padding: 16px 8px;
    color: var(--mirno-muted);
  }
</style>
