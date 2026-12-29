<script lang="ts">
  import { counted, inert, isComposing } from "@mirno/views";
  import { tick } from "svelte";
  import { useSetup } from "../../lib/setup/context";
  import { namesText } from "../../lib/setup/text";
  import FieldError from "./FieldError.svelte";

  /** The databases of a server with a box each. */
  let { labelledby }: { labelledby: string } = $props();

  const setup = useSetup();
  const { databases } = setup;
  const total = $derived(databases.names?.length ?? 0);
  const chosen = $derived(
    `${databases.picked.length} of ${counted(total, "database", "databases")} chosen`,
  );
  let list = $state<HTMLElement | undefined>();

  $effect(() =>
    setup.wizard.focusPicker.consume(() => {
      void tick().then(() => {
        list?.scrollIntoView({ block: "center" });
        list?.querySelector<HTMLElement>("input")?.focus();
      });
    }),
  );

  /**
   * Enter picks the one that is left and makes room for the next name. Which of several is meant
   * is the person's choice, so there it leads to them. Without a name it goes on to the next step.
   */
  function onSearchKey(event: KeyboardEvent): void {
    if (event.key !== "Enter" || event.repeat || isComposing(event)) return;
    event.preventDefault();
    if (databases.search.trim() === "") {
      if (setup.guided) void setup.wizard.next();
      return;
    }
    const [first, ...others] = databases.shown;
    if (first === undefined || setup.busy) return;
    if (others.length > 0) {
      list?.querySelector<HTMLElement>("li input")?.focus();
      return;
    }
    if (!databases.isPicked(first)) databases.toggle(first);
    databases.search = "";
  }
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
      onkeydown={onSearchKey}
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
    {databases.picked.length > 0 ? `${chosen}: ${namesText(databases.picked)}` : chosen}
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
    overflow-wrap: anywhere;
    color: var(--mirno-muted);
  }
</style>
