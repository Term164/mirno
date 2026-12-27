<script lang="ts">
  import { Key, Link2 } from "@lucide/svelte";
  import { defaults, type Cell, type ResultColumn } from "@mirno/contracts";
  import { displayCell, inert, isMonoColumn } from "@mirno/views";
  import type { Snippet } from "svelte";
  import type { RowStep } from "../../lib/follow/step.svelte";

  interface Props {
    step: RowStep;
    /** Names the card. The keyboard goes there when the row comes to the middle. */
    heading: Snippet;
    actions: Snippet;
    onRetry: () => void;
  }

  let { step, heading, actions, onRetry }: Props = $props();
  const { valueMaxChars } = defaults.row;

  interface Value {
    name: string;
    column: ResultColumn | null;
    cell: Cell | null;
    primary: boolean;
    foreign: boolean;
  }

  /** The columns as they were read, and the restricted ones that a server left out. */
  const values = $derived.by((): Value[] => {
    const { columns, cells } = step.shown ?? { columns: [], cells: [] };
    const { table } = step;
    const known = new Map(table.columns.map((column) => [column.name, column]));
    const foreign = new Set(table.foreignKeys.flatMap((key) => key.columns));
    const value = (name: string, at: number): Value => ({
      name,
      column: columns[at] ?? null,
      cell: known.get(name)?.restricted ? null : (cells[at] ?? null),
      primary: (known.get(name)?.primaryKeyPosition ?? null) !== null,
      foreign: foreign.has(name),
    });
    const read = columns.map(({ name }, at) => value(name, at));
    const left = table.columns.filter(
      ({ name, restricted }) => restricted && !columns.some((column) => column.name === name),
    );
    return columns.length === 0 ? [] : [...read, ...left.map(({ name }) => value(name, -1))];
  });

  /** Columns whose long value a person opened. */
  let opened = $state.raw<readonly string[]>([]);
</script>

<div class="card">
  <header>
    {@render heading()}
    {#if step.label.name !== null}<p class="name">{step.label.name}</p>{/if}
    <div class="actions">{@render actions()}</div>
  </header>

  {#if step.gone}
    <p class="says" role="status">This row is not in the table any more.</p>
  {:else if step.own?.kind === "failed"}
    <div class="says" role="alert">
      <p>{step.own.message}</p>
      <button type="button" class="m-btn small" onclick={onRetry}>Try again</button>
    </div>
  {:else if values.length === 0}
    <p class="says" role="status">Reading the row.</p>
  {/if}

  {#if values.length > 0}
    <dl>
      {#each values as { name, column, cell, primary, foreign } (name)}
        {const shown = $derived(cell && displayCell(cell))}
        {const long = $derived((shown?.text.length ?? 0) > valueMaxChars)}
        <dt>
          <span class="column" title={column?.databaseType}>{inert(name)}</span>
          {#if primary}<Key size={12} aria-label="Primary key" />{/if}
          {#if foreign}<Link2 size={12} aria-label="Foreign key" />{/if}
        </dt>
        <dd
          class={[shown?.kind ?? "hidden", shown && column && isMonoColumn(column) && "mono"]}
          title={shown?.description}
        >
          {#if !shown}
            Restricted
          {:else if long && !opened.includes(name)}
            {shown.text.slice(0, valueMaxChars)}…
            <button
              type="button"
              class="m-btn small"
              aria-label="Show all of {inert(name)}"
              onclick={() => (opened = [...opened, name])}
            >
              Show all
            </button>
          {:else}
            {shown.text}{#if shown.truncated}… <span class="cut">(cut off)</span>{/if}
          {/if}
        </dd>
      {/each}
    </dl>
  {/if}
</div>

<style>
  .card {
    border: 1px solid var(--mirno-accent);
    border-radius: var(--mirno-radius-card);
    outline: 1px solid var(--mirno-accent);
    background: var(--mirno-surface);
  }
  header {
    display: flex;
    flex-direction: column;
    gap: var(--mirno-space-1);
    padding: var(--mirno-space-3) var(--mirno-space-4);
    border-bottom: 1px solid var(--mirno-rule);
  }
  .name {
    margin: 0;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mirno-space-2);
    margin-top: var(--mirno-space-1);
  }
  .says {
    margin: 0;
    padding: var(--mirno-space-3) var(--mirno-space-4);
  }
  .says p {
    margin: 0 0 var(--mirno-space-2);
  }
  dl {
    display: grid;
    grid-template-columns: fit-content(50%) minmax(0, 1fr);
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-4);
  }
  dt,
  dd {
    margin: 0;
    padding: 5px 0;
    border-bottom: 1px solid var(--mirno-rule);
  }
  dt:last-of-type,
  dd:last-of-type {
    border-bottom: 0;
  }
  dt {
    display: flex;
    align-items: baseline;
    gap: var(--mirno-space-1);
    padding-right: var(--mirno-space-4);
    color: var(--mirno-muted);
  }
  dt :global(svg) {
    flex: none;
    align-self: center;
  }
  .column {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  dd {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  dd.mono {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  dd:is(.null, .empty, .binary, .unsupported, .hidden) {
    color: var(--mirno-muted);
  }
  dd.null {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    font-style: italic;
  }
  .cut {
    color: var(--mirno-muted);
  }
</style>
