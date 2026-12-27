<script lang="ts">
  import { ArrowLeft } from "@lucide/svelte";
  import { inert } from "@mirno/views";
  import { untrack } from "svelte";
  import { useApp } from "../context";
  import { linksOf, readFirst } from "../lib/follow/links";
  import type { RowStep } from "../lib/follow/step.svelte";
  import { appear } from "../lib/motion";
  import type { RowTab } from "../lib/state/tabs.svelte";
  import CatalogError from "./CatalogError.svelte";
  import LinkSection from "./follow/LinkSection.svelte";
  import RowCard from "./follow/RowCard.svelte";
  import IconButton from "./IconButton.svelte";

  let { tab }: { tab: RowTab } = $props();
  const app = useApp();
  const id = $props.id();

  const cat = $derived(app.connections.catalogs.get(tab.connectionId));
  const connection = $derived(app.connection(tab.connectionId));
  const connected = $derived(connection?.status.kind === "connected");
  const here = $derived(tab.here);
  const links = $derived(
    here ? linksOf(cat?.catalog?.tables ?? [], here.table) : { belongsTo: [], pointsHere: [] },
  );
  const lonely = $derived(links.belongsTo.length + links.pointsHere.length === 0);
  const reading = $derived(
    new Set(connected && !here?.gone ? readFirst(links).map((link) => link.id) : []),
  );

  $effect(() => app.connections.ensureCatalog(tab.connectionId));
  $effect(() => {
    // Goes on when the row, the index or the connection changes.
    void here;
    void cat?.catalog;
    if (connected) untrack(() => void app.rows.read(tab));
  });

  const nameOf = (step: RowStep): string => inert(`${step.table.name} ${step.label.key}`.trim());

  /** The keyboard goes to the row in the middle, and what was scrolled starts at its top. */
  function arrive(heading: HTMLElement): void {
    $effect(() => tab.focus.consume(() => heading.focus()));
  }
</script>

<div class="way-and-row">
  {#if tab.steps.length > 1}
    <nav aria-label="The rows you came along">
      <IconButton icon={ArrowLeft} label="Back" onclick={() => tab.backTo(tab.steps.length - 2)} />
      <ol>
        {#each tab.steps as step, at (at)}
          <li>
            {#if step === here}
              <span aria-current="true">{nameOf(step)}</span>
            {:else}
              <button type="button" class="m-btn small quiet" onclick={() => tab.backTo(at)}>
                {nameOf(step)}
              </button>
            {/if}
          </li>
        {/each}
      </ol>
    </nav>
  {/if}

  {#if cat?.status === "error" && !cat.catalog}
    <CatalogError
      message={cat.error?.message}
      onRetry={() => void app.connections.loadCatalog(tab.connectionId, true)}
    />
  {/if}

  {#if here}
    {#key here}
      <div class="scroll" in:appear>
        <div class={["row", lonely && "lonely"]}>
          <section class="middle" aria-labelledby="{id}-row">
            <RowCard step={here} onRetry={() => void app.rows.readRow(here)}>
              {#snippet heading()}
                <h2 id="{id}-row" tabindex="-1" {@attach arrive}>{nameOf(here)}</h2>
              {/snippet}
              {#snippet actions()}
                {const { own } = $derived(here)}
                {#if own?.kind === "read" && !here.gone}
                  <button
                    type="button"
                    class="m-btn small"
                    onclick={() => void app.rows.openAsTable(tab, own.found)}
                  >
                    Open as a table
                  </button>
                {/if}
                {#if !lonely}
                  <button
                    type="button"
                    class="m-btn small"
                    onclick={() => app.queries.openMap(tab.connectionId, [here.table])}
                  >
                    Show on the map
                  </button>
                {/if}
              {/snippet}
            </RowCard>
            {#if connection && !connected}
              <p class="note">{inert(connection.name)} is not connected. Nothing more is read.</p>
            {:else if lonely && cat?.catalog}
              <p class="note">
                The database has no foreign keys for {inert(here.table.name)}, so nothing says which
                rows it is connected to.
              </p>
            {/if}
          </section>
          {#each [{ title: "Belongs to", side: "right" as const, of: links.belongsTo }, { title: "Rows that belong to it", side: "left" as const, of: links.pointsHere }] as { title, side, of } (side)}
            {#if of.length > 0 && !here.gone}
              <LinkSection
                {title}
                {side}
                step={here}
                links={of}
                {reading}
                onLook={(link) => void app.rows.look(here, link)}
                onGo={(found, row) => app.rows.go(tab, found, row)}
                onOpen={(found) => void app.rows.openAsTable(tab, found)}
              />
            {/if}
          {/each}
        </div>
      </div>
    {/key}
  {/if}
</div>

<style>
  .way-and-row {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  nav {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--mirno-space-1);
    padding: var(--mirno-space-2) var(--mirno-space-4);
    border-bottom: 1px solid var(--mirno-rule);
  }
  ol {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    min-width: 0;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  ol li {
    display: flex;
    align-items: center;
    min-width: 0;
  }
  ol li + li::before {
    content: "›" / "";
    color: var(--mirno-muted);
  }
  ol span {
    padding: 0 var(--mirno-space-2);
    font-weight: 600;
  }
  .scroll {
    --row-gap: var(--mirno-space-6);
    flex: 1;
    min-height: 0;
    overflow: auto;
    background: var(--mirno-canvas);
    container: row / inline-size;
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: var(--mirno-space-5);
    box-sizing: border-box;
    max-width: 640px;
    margin: 0 auto;
    padding: var(--mirno-space-5) var(--mirno-space-4);
  }
  .middle {
    min-width: 0;
  }
  h2 {
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  h2:focus:not(:focus-visible) {
    outline: none;
  }
  .note {
    margin: var(--mirno-space-3) 0 0;
    color: var(--mirno-muted);
  }

  /* As on the map, a table stands to the left of the ones it points at. */
  @container row (min-width: 720px) {
    .row:not(.lonely) {
      --half: calc(var(--row-gap) / 2);
      /* How far down the lines meet a card. */
      --at: 18px;
      display: grid;
      grid-template: auto auto / [left] minmax(0, 1fr) [middle] minmax(0, 1.25fr) [right] minmax(
          0,
          1fr
        );
      gap: 0 var(--row-gap);
      max-width: 1240px;
    }
    .row:not(.lonely, :has(:global(.right))) {
      grid-template-columns: [left] minmax(0, 1fr) [middle] minmax(0, 1.25fr);
      max-width: 860px;
    }
    .row:not(.lonely, :has(:global(.left))) {
      grid-template-columns: [middle] minmax(0, 1.25fr) [right] minmax(0, 1fr);
      max-width: 860px;
    }
    .row:not(.lonely) .middle {
      position: relative;
      grid-row: 2;
      grid-column: middle;
    }
    /* The last part of the line from the rows that point here, with the arrow, and the first of the other. */
    .row:has(:global(.left li)) .middle::before,
    .row:has(:global(.right li)) .middle::after {
      content: "";
      position: absolute;
      top: var(--at);
      width: var(--half);
      border-top: 1.5px solid var(--mirno-edge);
    }
    .middle::before {
      right: 100%;
    }
    .middle::after {
      left: 100%;
    }
    .row:has(:global(.left li)) h2::before {
      content: "";
      position: absolute;
      top: calc(var(--at) - 4px);
      right: 100%;
      border: 5px solid transparent;
      border-left: 8px solid var(--mirno-edge);
      border-right: 0;
    }
  }
  @container row (min-width: 1000px) {
    .row {
      --row-gap: var(--mirno-space-7);
    }
  }
</style>
