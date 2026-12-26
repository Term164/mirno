<script lang="ts">
  import { Key, Link2, Plus } from "@lucide/svelte";
  import { counted, inert } from "@mirno/views";
  import { defaults } from "@mirno/contracts";
  import { appear } from "../../lib/motion";
  import type { MapLayout } from "../../lib/map/layout";

  interface Props {
    layout: MapLayout;
    scale: number;
    /** The tables it is about. They stand out. */
    asked: readonly string[];
    /** How many tables next to one are not on the map. */
    hidden?: (key: string) => number;
    /** Without these it is a picture that nothing can be done in. */
    onChoose?: (key: string) => void;
    onGrow?: (key: string) => void;
  }

  let { layout, scale, asked, hidden, onChoose, onGrow }: Props = $props();

  const { headerPx, rowPx } = defaults.map;
  const arrow = $props.id();
  /** The table under the pointer or with the focus. */
  let touched = $state<string | null>(null);
  const about = $derived(asked.length === 1 ? (asked[0] ?? null) : null);
  /** The table whose lines stand out. */
  const lit = $derived(touched ?? about);
  const near = $derived(
    touched === null
      ? null
      : new Set([
          lit,
          ...layout.lines
            .filter((l) => l.from === lit || l.to === lit)
            .flatMap((l) => [l.from, l.to]),
        ]),
  );
</script>

<div class="space" style:width="{layout.width * scale}px" style:height="{layout.height * scale}px">
  <div
    class="canvas"
    style:width="{layout.width}px"
    style:height="{layout.height}px"
    style:transform="scale({scale})"
  >
    <svg width={layout.width} height={layout.height} aria-hidden="true">
      <defs>
        {#each ["quiet", "loud"] as tone (tone)}
          <marker
            id="{arrow}-{tone}"
            class={tone}
            viewBox="0 0 8 8"
            refX="7"
            refY="4"
            markerWidth="8"
            markerHeight="8"
            markerUnits="userSpaceOnUse"
            orient="auto"
          >
            <path d="M0 0L8 4L0 8Z" />
          </marker>
        {/each}
      </defs>
      {#each layout.lines as line (line.id)}
        {const loud = $derived(lit !== null && (line.from === lit || line.to === lit))}
        <path
          class={["line", loud && "loud"]}
          d={line.path}
          marker-end="url(#{arrow}-{loud ? 'loud' : 'quiet'})"
        />
      {/each}
    </svg>
    {#each layout.boxes as box (box.key)}
      {const left = $derived(hidden?.(box.key) ?? 0)}
      <div
        class={[
          "box",
          asked.includes(box.key) && "asked",
          near !== null && !near.has(box.key) && "far",
        ]}
        role="group"
        aria-label={inert(box.table.name)}
        data-key={box.key}
        style:left="{box.x}px"
        style:top="{box.y}px"
        style:width="{box.width}px"
        style:height="{box.height}px"
        in:appear
        onpointerenter={() => (touched = box.key)}
        onpointerleave={() => (touched = null)}
        onfocusin={() => (touched = box.key)}
        onfocusout={() => (touched = null)}
      >
        <div class="head" style:height="{headerPx}px">
          {#if onChoose}
            <button
              type="button"
              class="name"
              title={about === box.key
                ? "Show all tables"
                : `Show only ${inert(box.table.name)} and the tables next to it`}
              aria-pressed={about === box.key}
              onclick={({ detail }) => {
                // The second click of a double click is not a second choice.
                if (detail < 2) onChoose(box.key);
              }}
            >
              {inert(box.table.name)}
            </button>
          {:else}
            <span class="name">{inert(box.table.name)}</span>
          {/if}
          {#if onGrow && left > 0}
            <button
              type="button"
              class="grow"
              aria-label="Add {left} more connected to {inert(box.table.name)}"
              title="Add {left} more connected to {inert(box.table.name)}"
              onclick={() => onGrow(box.key)}
            >
              <Plus size={12} aria-hidden="true" />{left}
            </button>
          {/if}
        </div>
        {#each box.rows as row (row.name)}
          <div class="row" style:height="{rowPx}px">
            {#if row.primary}<Key size={12} aria-label="Primary key" />{:else if row.foreign}<Link2
                size={12}
                aria-label="Foreign key"
              />{:else}<span class="blank"></span>{/if}
            <span class="column">{inert(row.name)}</span>
            <span class="type">{inert(row.type)}</span>
          </div>
        {/each}
        {#if box.more > 0}
          <p class="more" style:height="{rowPx}px">
            {counted(box.more, "more column", "more columns")}
          </p>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .space {
    position: relative;
    margin: auto;
  }
  .canvas {
    position: absolute;
    top: 0;
    left: 0;
    transform-origin: 0 0;
  }
  svg {
    position: absolute;
    inset: 0;
  }
  .line {
    fill: none;
    stroke: var(--mirno-edge);
    stroke-width: 1.5;
  }
  .line.loud {
    stroke: var(--mirno-accent);
    stroke-width: 2;
  }
  marker.quiet {
    fill: var(--mirno-edge);
  }
  marker.loud {
    fill: var(--mirno-accent);
  }
  .box {
    position: absolute;
    box-sizing: border-box;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font-size: var(--mirno-text-meta);
    line-height: 16px;
  }
  .box.asked {
    outline: 1px solid var(--mirno-accent);
    border-color: var(--mirno-accent);
  }
  .box.far {
    border-color: var(--mirno-rule);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 6px 0 12px;
  }
  .name {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font-size: var(--mirno-text-ui);
    font-weight: 600;
    line-height: 24px;
    overflow: hidden;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* The whole table can be clicked. The name is what a screen reader and the keyboard get. */
  button.name::after {
    position: absolute;
    inset: 0;
    border-radius: inherit;
    content: "";
    cursor: pointer;
  }
  button.name:focus-visible {
    outline: none;
  }
  button.name:focus-visible::after {
    border-radius: var(--mirno-radius-card);
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
  .box:has(button.name:hover) {
    border-color: var(--mirno-accent);
  }
  .grow {
    /* Above the area that belongs to the name. */
    position: relative;
    z-index: 1;
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 1px;
    min-width: 28px;
    height: 24px;
    padding: 0 6px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .grow:hover {
    background: var(--mirno-hover);
    color: var(--mirno-ink);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 12px;
    font-family: var(--mirno-font-mono);
  }
  .row :global(svg),
  .blank {
    position: static;
    flex: none;
    width: 12px;
    color: var(--mirno-muted);
  }
  .column {
    flex: 0 1 auto;
    min-width: 4ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .type {
    flex: 0 100 auto;
    min-width: 0;
    margin-left: auto;
    color: var(--mirno-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .more {
    display: flex;
    align-items: center;
    margin: 0;
    padding: 0 12px 0 30px;
    color: var(--mirno-muted);
  }
</style>
