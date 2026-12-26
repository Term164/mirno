<script lang="ts">
  import { Pencil } from "@lucide/svelte";
  import { defaults } from "@mirno/contracts";
  import { counted, inert } from "@mirno/views";
  import { tick } from "svelte";
  import { appear } from "../../lib/motion";
  import { gridOf, holds, sizesOf } from "../../lib/map/area-size";
  import { REST, type Area, type Overview } from "../../lib/map/areas";
  import { arrange } from "../../lib/map/arrange";
  import IconButton from "../IconButton.svelte";
  import InlineRename from "../InlineRename.svelte";

  /** The areas of a database, each as large as what it holds, and the lines between them. */
  interface Props {
    overview: Overview;
    /** How wide the pane is. The areas take as many columns as fit, and get small where few do. */
    room: number;
    onOpen: (key: string) => void;
    /** Gives an area another name. Null where they have none of their own. */
    onRename: ((key: string, text: string) => void) | null;
    /** The areas whose name is only suggested. */
    suggested: ReadonlySet<string>;
  }

  let { overview, room, onOpen, onRename, suggested }: Props = $props();

  const { namesShown } = defaults.map.areas;
  const { marginPx } = defaults.map;
  const { nameMaxChars } = defaults.limits.areaNames;

  const grid = $derived(gridOf(overview.areas.length, room));
  const sizes = $derived(sizesOf(overview.areas, grid.smallest));
  const placed = $derived.by(() => {
    const { columns, cellWidthPx, cellHeightPx, gapXPx, gapYPx } = grid;
    const byKey = new Map(overview.areas.map((area) => [area.key, area]));
    return arrange([...byKey.keys()], overview.links, columns).flatMap((key, at) => {
      const area = byKey.get(key);
      if (!area) return [];
      const size = sizes.get(key) ?? 1;
      return [
        {
          area,
          x: (at % columns) * (cellWidthPx + gapXPx) + cellWidthPx / 2,
          y: Math.floor(at / columns) * (cellHeightPx + gapYPx) + cellHeightPx / 2,
          width: Math.round(cellWidthPx * size),
          height: Math.round(cellHeightPx * size),
        },
      ];
    });
  });
  const width = $derived(grid.columns * (grid.cellWidthPx + grid.gapXPx) - grid.gapXPx);
  const height = $derived(
    Math.ceil(placed.length / grid.columns) * (grid.cellHeightPx + grid.gapYPx) - grid.gapYPx,
  );

  const lines = $derived.by(() => {
    const at = new Map(placed.map((place) => [place.area.key, place]));
    return overview.links.flatMap(({ between: [a, b], keys }) => {
      const [from, to] = [at.get(a), at.get(b)];
      return from && to ? [{ a, b, from, to, thick: 1 + Math.sqrt(keys) / 2 }] : [];
    });
  });

  /** What an area holds, by name. A suggested name stands beside what it was made from. */
  function examplesOf(area: Area): string {
    const names = area.tables
      .map((table) => table.name)
      .filter((name) => name !== area.label)
      .slice(0, namesShown)
      .join(", ");
    return suggested.has(area.key) ? `Suggested for ${names}` : names;
  }

  let renaming = $state<string | null>(null);
  let list: HTMLElement;

  /** Closes the field. The keyboard goes on at the area, unless the person clicked elsewhere. */
  async function settle(key: string): Promise<void> {
    renaming = null;
    await tick();
    if (document.activeElement !== document.body) return;
    const own = [...list.children].find((li) => (li as HTMLElement).dataset["key"] === key);
    own?.querySelector<HTMLElement>("button.name")?.focus();
  }

  /** The area under the pointer or with the focus. */
  let touched = $state<string | null>(null);
  const near = $derived(
    touched === null
      ? null
      : new Set([
          touched,
          ...lines.filter((l) => l.a === touched || l.b === touched).flatMap((l) => [l.a, l.b]),
        ]),
  );
</script>

<div
  class={["areas", grid.compact && "compact"]}
  style:width="{width}px"
  style:height="{height}px"
  style:margin="{marginPx}px auto"
>
  <svg {width} {height} aria-hidden="true">
    {#each lines as line (`${line.a} ${line.b}`)}
      <line
        class={["link", (line.a === touched || line.b === touched) && "loud"]}
        x1={line.from.x}
        y1={line.from.y}
        x2={line.to.x}
        y2={line.to.y}
        stroke-width={line.thick}
      />
    {/each}
  </svg>
  <ul aria-label="Areas" bind:this={list}>
    {#each placed as { area, x, y, width: wide, height: high } (area.key)}
      <li
        class={[
          near !== null && !near.has(area.key) && "far",
          suggested.has(area.key) && "suggested",
        ]}
        data-key={area.key}
        style:left="{x - wide / 2}px"
        style:top="{y - high / 2}px"
        style:width="{wide}px"
        style:height="{high}px"
        in:appear
        onpointerenter={() => (touched = area.key)}
        onpointerleave={() => (touched = null)}
        onfocusin={() => (touched = area.key)}
        onfocusout={() => (touched = null)}
      >
        <div class="words">
          {#if renaming === area.key}
            <InlineRename
              class="m-input area-name"
              label="Name of {inert(area.label)}"
              value={area.label}
              maxLength={nameMaxChars}
              onCommit={(text) => {
                if (text !== area.label) onRename?.(area.key, text);
                void settle(area.key);
              }}
              onCancel={() => void settle(area.key)}
            />
          {:else}
            <button
              type="button"
              class="name"
              title="Show the tables of {inert(area.label)}"
              onclick={() => onOpen(area.key)}
            >
              {inert(area.label)}
            </button>
          {/if}
          <span class="holds">
            {grid.compact ? counted(area.tables.length, "table", "tables") : holds(area)}
          </span>
          {#if !grid.compact}<span class="examples">{inert(examplesOf(area))}</span>{/if}
        </div>
        {#if onRename && area.key !== REST && renaming !== area.key}
          <span class="rename">
            <IconButton
              icon={Pencil}
              size={14}
              label="Rename {inert(area.label)}"
              onclick={() => (renaming = area.key)}
            />
          </span>
        {/if}
      </li>
    {/each}
  </ul>
</div>

<style>
  .areas {
    position: relative;
  }
  svg {
    position: absolute;
    inset: 0;
  }
  .link {
    stroke: var(--mirno-edge);
    opacity: 0.6;
  }
  .link.loud {
    stroke: var(--mirno-accent);
    opacity: 1;
  }
  ul {
    position: absolute;
    inset: 0;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    position: absolute;
    box-sizing: border-box;
    padding: 12px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
  }
  /* One line after the other. What has no room below goes beside them, out of sight. */
  .words {
    display: flex;
    flex-flow: column wrap;
    justify-content: center;
    gap: 4px;
    height: 100%;
    overflow: hidden;
  }
  .words > * {
    box-sizing: border-box;
    width: 100%;
  }
  .compact li {
    padding: 8px;
  }
  .compact .words {
    gap: 0;
  }
  li.suggested {
    border-style: dashed;
  }
  li.far {
    border-color: var(--mirno-rule);
  }
  li:has(.name:hover) {
    border-color: var(--mirno-accent);
  }
  .name {
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font-size: var(--mirno-text-heading);
    font-weight: 600;
    line-height: var(--mirno-leading-heading);
    text-align: left;
  }
  .compact .name {
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  .name {
    display: -webkit-box;
    flex: none;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow-wrap: anywhere;
  }
  .holds,
  .examples {
    flex: none;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* All of the area can be clicked. The name is what a screen reader and the keyboard get. */
  .name::after {
    position: absolute;
    inset: 0;
    border-radius: inherit;
    content: "";
    cursor: pointer;
  }
  .name:focus-visible {
    outline: none;
  }
  .name:focus-visible::after {
    border-radius: var(--mirno-radius-card);
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
  /* Lies over the area, so that it can be clicked by itself. */
  .rename {
    position: absolute;
    top: 4px;
    right: 4px;
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    opacity: 0;
  }
  li:hover .rename,
  .rename:focus-within {
    transition: opacity var(--mirno-duration-hover);
    opacity: 1;
  }
  li :global(.area-name) {
    min-width: 0;
  }
  .holds,
  .examples {
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .holds {
    font-variant-numeric: tabular-nums;
  }
  .examples {
    color: var(--mirno-muted);
  }
</style>
