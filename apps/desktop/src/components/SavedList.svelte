<script lang="ts">
  import { Trash } from "@lucide/svelte";
  import { useApp } from "../context";
  import IconButton from "./IconButton.svelte";

  const app = useApp();
</script>

{#if app.queries.saved.length === 0}
  <p class="empty">Saved SQL appears here. Use Save on a tab to keep a query.</p>
{:else}
  <ul>
    {#each app.queries.saved as query (query.id)}
      <li>
        <button
          type="button"
          class="open"
          title={query.sql}
          onclick={() => void app.queries.openSaved(query)}
        >
          <span class="title">{query.title}</span>
          <span class="meta">
            {app.connection(query.target.connectionId)?.name ?? "Connection removed"}
          </span>
        </button>
        <IconButton
          icon={Trash}
          label="Delete saved query {query.title}"
          onclick={() => void app.queries.deleteSaved(query.id)}
        />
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
  li {
    display: flex;
    align-items: center;
    border-radius: var(--mirno-radius-control);
  }
  li:hover {
    background: var(--mirno-hover);
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    padding: 4px 8px;
    border: 0;
    background: none;
    text-align: left;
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
