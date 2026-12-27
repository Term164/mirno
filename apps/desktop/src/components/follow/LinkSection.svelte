<script lang="ts">
  import type { FoundRows } from "@mirno/contracts";
  import { inert } from "@mirno/views";
  import { canBeFollowed, leadsNowhere, type Link } from "../../lib/follow/links";
  import type { RowStep } from "../../lib/follow/step.svelte";
  import FoundRow from "./FoundRow.svelte";

  interface Props {
    title: string;
    side: "left" | "right";
    step: RowStep;
    links: readonly Link[];
    /** The links that are read without being asked for, by their id. */
    reading: ReadonlySet<string>;
    onLook: (link: Link) => void;
    onGo: (found: FoundRows, row: number) => void;
    onOpen: (found: FoundRows) => void;
  }

  let { title, side, step, links, reading, onLook, onGo, onOpen }: Props = $props();
  const id = $props.id();

  const nowhere = (link: Link) =>
    step.shown && leadsNowhere(link, step.table, step.shown.columns, step.shown.cells);
  const list = (names: readonly string[]): string => inert([...new Set(names)].join(", "));

  /** What there is nothing to show of is said in one line, so that the rows stand out. */
  const parts = $derived.by(() => {
    const groups: Link[] = [];
    const without: string[] = [];
    const empty: string[] = [];
    const hidden: string[] = [];
    for (const link of links) {
      const why = nowhere(link);
      const read = step.links.get(link.id);
      if (why) (why.kind === "empty" ? empty : hidden).push(...why.columns);
      else if (
        link.link.side === "pointsHere" &&
        read?.kind === "read" &&
        read.found.rows.length === 0
      )
        without.push(link.other.name);
      else groups.push(link);
    }
    return { groups, without, empty, hidden };
  });
</script>

<section class={["side", side]} aria-labelledby={id}>
  <h3 {id}>{title}</h3>
  <div class="body">
    {#if parts.groups.length > 0}
      <ul>
        {#each parts.groups as link (link.id)}
          {const { other } = $derived(link)}
          {const read = $derived(step.links.get(link.id))}
          {const name = $derived(inert(other.name))}
          <li aria-label={name}>
            <div class="group">
              <p class="head">
                <span class="table">{name}</span>
                <span class="through">{list(link.link.columns)}</span>
              </p>
              {#if read?.kind === "read"}
                {const { found } = $derived(read)}
                {#each found.rows as cells, row (row)}
                  <FoundRow
                    table={other}
                    columns={found.columns}
                    {cells}
                    said={link.link.side === "pointsHere" ? link.link.columns : []}
                    onGo={canBeFollowed(other) ? () => onGo(found, row) : null}
                  />
                {:else}
                  <p class="says">No row in {name} has this value.</p>
                {/each}
                {#if found.more}
                  <p class="says">
                    The first {found.rows.length}.
                    <button
                      type="button"
                      class="m-btn small"
                      aria-label="Open all rows of {name} as a table"
                      onclick={() => onOpen(found)}
                    >
                      Open all as a table
                    </button>
                  </p>
                {/if}
              {:else if read?.kind === "failed"}
                <div class="says" role="status">
                  <p>{read.message}</p>
                  <button type="button" class="m-btn small" onclick={() => onLook(link)}>
                    Try again
                  </button>
                </div>
              {:else if read?.kind === "reading" || reading.has(link.id)}
                <p class="says">Reading.</p>
              {:else}
                <div class="says">
                  <p>{link.slow ?? "Not read yet."}</p>
                  <button
                    type="button"
                    class="m-btn small"
                    aria-label="Look in {name}"
                    onclick={() => onLook(link)}
                  >
                    Look
                  </button>
                </div>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}
    {#if parts.without.length > 0}<p class="none">No rows in {list(parts.without)}.</p>{/if}
    {#if parts.empty.length > 0}<p class="none">No value in {list(parts.empty)}.</p>{/if}
    {#if parts.hidden.length > 0}
      <p class="none">Not looked for, because the column is restricted: {list(parts.hidden)}.</p>
    {/if}
  </div>
</section>

<style>
  .side {
    min-width: 0;
  }
  h3 {
    margin: 0 0 var(--mirno-space-2);
    color: var(--mirno-muted);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-weight: 600;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--mirno-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    position: relative;
  }
  .group {
    overflow: hidden;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
  }
  .head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--mirno-space-2);
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-bottom: 1px solid var(--mirno-rule);
  }
  .table {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .through {
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    overflow-wrap: anywhere;
  }
  .says {
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    color: var(--mirno-muted);
  }
  .says p {
    margin: 0 0 var(--mirno-space-2);
  }
  .none {
    margin: var(--mirno-space-3) 0 0;
    color: var(--mirno-muted);
    overflow-wrap: anywhere;
  }
  .none:first-child {
    margin-top: 0;
  }

  /*
   * The lines between the row and its groups. Each group draws its own part of the line that runs
   * down between the columns, so they fit whatever height the groups have.
   */
  @container row (min-width: 720px) {
    .side {
      display: grid;
      grid-row: 1 / 3;
      /* As wide as its column, also when a row in it is longer. */
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: subgrid;
    }
    .left {
      grid-column: left;
    }
    .right {
      grid-column: right;
    }
    li::before,
    li::after {
      content: "";
      position: absolute;
      border: 0 solid var(--mirno-edge);
    }
    li::before {
      top: var(--at);
      width: var(--half);
      border-top-width: 1.5px;
    }
    li::after {
      top: 0;
      bottom: calc(-1 * var(--mirno-space-3));
      border-left-width: 1.5px;
    }
    .left li::before {
      left: 100%;
    }
    .left li::after {
      left: calc(100% + var(--half));
    }
    .right li::before {
      right: 100%;
    }
    .right li::after {
      right: calc(100% + var(--half));
    }
    li:first-child::after {
      top: var(--at);
    }
    li:last-child::after {
      bottom: auto;
      height: var(--at);
    }
    li:only-child::after {
      display: none;
    }
    /* A line ends in an arrow at the row that is pointed at, as on the map. */
    .right .group::before {
      content: "";
      position: absolute;
      top: calc(var(--at) - 4px);
      right: 100%;
      border: 5px solid transparent;
      border-left: 8px solid var(--mirno-edge);
      border-right: 0;
    }
  }
</style>
