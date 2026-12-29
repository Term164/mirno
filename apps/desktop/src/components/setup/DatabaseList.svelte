<script lang="ts">
  import { counted, inert } from "@mirno/views";
  import { tick } from "svelte";
  import { useSetup } from "../../lib/setup/context";
  import FieldError from "./FieldError.svelte";

  /** The databases of a server with a box each. */
  let { labelledby }: { labelledby: string } = $props();

  const setup = useSetup();
  const { databases } = setup;
  const total = $derived(databases.names?.length ?? 0);
  let list = $state<HTMLElement | undefined>();

  $effect(() =>
    setup.wizard.focusPicker.consume(() => {
      void tick().then(() => {
        list?.scrollIntoView({ block: "center" });
        list?.querySelector<HTMLElement>("input")?.focus();
      });
    }),
  );
</script>

<div class="databases" role="group" aria-labelledby={labelledby} bind:this={list}>
  <label class="search">
    <span>Search databases</span>
    <input
      class="m-input"
      type="search"
      autocomplete="off"
      spellcheck="false"
      bind:value={databases.search}
    />
  </label>
  {#if databases.shown.length > 0}
    <ul aria-labelledby={labelledby}>
      {#each databases.shown as name (name)}
        <li>
          <label>
            <input
              type="checkbox"
              checked={databases.isPicked(name)}
              disabled={setup.busy}
              onchange={() => databases.toggle(name)}
            />
            <span>{inert(name)}</span>
            {#if databases.isNew(name)}<span class="new">New</span>{/if}
          </label>
        </li>
      {/each}
    </ul>
    <button
      type="button"
      class="m-btn"
      disabled={setup.busy}
      onclick={() => databases.toggleShown()}
    >
      {databases.allShownPicked ? "Clear" : "Choose"} all {databases.shown.length}
    </button>
  {/if}
  <p class="muted" role="status">
    {#if databases.shown.length === 0}No database has this in its name.{/if}
    {databases.picked.length} of {counted(total, "database", "databases")} chosen
  </p>
  {#if databases.missing}<FieldError message="Choose at least one database." />{/if}
</div>

<style>
  .databases {
    display: grid;
    gap: var(--mirno-space-2);
    justify-items: start;
  }
  .search {
    display: grid;
    gap: 4px;
    width: 100%;
    font-weight: 600;
  }
  ul {
    width: 100%;
    box-sizing: border-box;
    max-height: 16rem;
    overflow: auto;
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    list-style: none;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-card);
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
  .new {
    margin-left: auto;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .muted {
    color: var(--mirno-muted);
  }
</style>
