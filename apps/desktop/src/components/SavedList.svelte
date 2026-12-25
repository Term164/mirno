<script lang="ts">
  import { Trash } from "@lucide/svelte";
  import { useApp } from "../context";
  import IconButton from "./IconButton.svelte";
  import ListEntry from "./ListEntry.svelte";

  const app = useApp();
</script>

{#if app.queries.saved.length === 0}
  <p class="mirno-empty">Saved SQL appears here. Use Save on a tab to keep a query.</p>
{:else}
  <ul class="mirno-list">
    {#each app.queries.saved as query (query.id)}
      <ListEntry
        title={query.title}
        meta={app.connection(query.target.connectionId)?.name ?? "Connection removed"}
        hint={query.sql}
        onOpen={() => void app.queries.openSaved(query)}
      >
        {#snippet actions()}
          <IconButton
            icon={Trash}
            label="Delete saved query {query.title}"
            onclick={() => void app.queries.deleteSaved(query.id)}
          />
        {/snippet}
      </ListEntry>
    {/each}
  </ul>
{/if}
