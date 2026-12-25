<script lang="ts">
  import type { RestrictedColumn } from "@mirno/contracts";
  import { counted, inert } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import FieldError from "./FieldError.svelte";

  const setup = useSetup();
  const { columns } = setup;
  const problem = $derived(setup.fields.of("restricted"));
  const most = $derived(setup.limits.restrictedColumnsMax);
  const hidden = $derived(setup.values.restricted.length);
  const checking = $derived(setup.checkSession.checking);
  /** Why there is nothing to choose from after a check. */
  const unread = $derived(
    setup.checkSession.error?.message ??
      setup.connectionReport?.steps.find((step) => step.status !== "passed")?.message ??
      null,
  );
  const id = $props.id();
</script>

{#snippet list(entries: readonly RestrictedColumn[], label: string)}
  <ul aria-label={label}>
    {#each entries as entry (`${entry.table}\u0000${entry.column}`)}
      {const ticked = $derived(columns.isHidden(entry))}
      <li>
        <label>
          <input
            type="checkbox"
            checked={ticked}
            disabled={!ticked && columns.full}
            onchange={() => columns.toggle(entry)}
          />
          <span>
            <code>{inert(entry.column)}</code> <span class="in">in {inert(entry.table)}</span>
          </span>
        </label>
      </li>
    {/each}
  </ul>
{/snippet}

<div class="columns" role="group" aria-labelledby="{id}-title">
  <p class="title" id="{id}-title">Hide these columns from agents</p>
  {#if columns.listed.length > 0}
    {@render list(columns.listed, "Columns to hide")}
  {:else if setup.tables}
    <p class="muted">No column has a name like a password, a key or a code.</p>
  {/if}
  {#if problem}
    <FieldError message={problem} />
  {:else if columns.full}
    <p class="muted" role="status">You can hide at most {counted(most, "column", "columns")}.</p>
  {/if}

  {#if setup.tables === null}
    <p class="muted">
      {#if unread && !checking}
        The tables could not be read, so there are no columns to choose from. {unread}
      {:else}
        Mirno has to connect to list the columns.
      {/if}
    </p>
    <button
      type="button"
      class="m-btn"
      aria-disabled={setup.checkBlocker ? "true" : undefined}
      onclick={async () => {
        await setup.check({ quietly: true });
        if (setup.guided) columns.suggest();
      }}
    >
      {checking ? "Connecting" : "List the columns"}
    </button>
  {:else if columns.choosing}
    <div class="others">
      <label class="search">
        <span>Search columns</span>
        <!-- svelte-ignore a11y_autofocus -->
        <input
          class="m-input"
          type="search"
          autocomplete="off"
          spellcheck="false"
          autofocus
          bind:value={columns.search}
        />
      </label>
      {#if columns.others.length > 0}
        <div class="scroller">{@render list(columns.others, "Other columns")}</div>
      {/if}
      <p class="muted" role="status">
        {#if columns.matching === 0}
          No other column has this name.
        {:else if columns.matching > columns.others.length}
          {columns.others.length} of {counted(columns.matching, "column", "columns")}. Search to see
          the others.
        {:else}
          {counted(columns.matching, "column", "columns")}
        {/if}
      </p>
      <button type="button" class="m-btn" onclick={() => columns.close()}>Done</button>
    </div>
  {:else}
    <button type="button" class="m-btn" onclick={() => columns.open()}>Choose others</button>
  {/if}
  <p class="mirno-sr-only" role="status">{counted(hidden, "column", "columns")} hidden</p>
</div>

<style>
  .columns,
  .others {
    display: grid;
    gap: var(--mirno-space-2);
    justify-items: start;
  }
  .title {
    font-weight: 600;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li label {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    min-height: var(--mirno-hit);
    overflow-wrap: anywhere;
  }
  li input {
    flex: none;
    margin: 0;
  }
  code {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
  .in,
  .muted {
    color: var(--mirno-muted);
  }
  .others {
    width: 100%;
    box-sizing: border-box;
    padding: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-card);
  }
  .search {
    display: grid;
    gap: 4px;
    width: 100%;
    font-weight: 600;
  }
  .scroller {
    width: 100%;
    max-height: 12rem;
    overflow: auto;
  }
</style>
