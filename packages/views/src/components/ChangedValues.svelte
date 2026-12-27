<script lang="ts">
  import type { ChangeAction, RowChange } from "@mirno/contracts";
  import { ArrowRight } from "@lucide/svelte";
  import { displayCell, pluralRows } from "../format/cell";
  import { exact, inert } from "../format/inert";
  import { differsOnlyInSpaces, findNamed, staysAsItIs } from "../format/review";

  /**
   * What a change does, to read at a glance: each row by its key, and each value with the one that
   * takes its place. A row that is added or deleted has one value for each column. Many rows are
   * folded, and one press lists them all.
   */
  interface Props {
    action: ChangeAction;
    rows: readonly RowChange[];
    /** How many rows are listed at first. */
    max: number;
  }

  let { action, rows, max }: Props = $props();

  const LABELS: Partial<Record<ChangeAction, string>> & { update: string } = {
    update: "Old and new values",
    insert: "Values of the new rows",
    delete: "Values of the rows to delete",
  };

  let all = $state(false);
  const listed = $derived(all ? rows : rows.slice(0, max));
  const left = $derived(rows.length - listed.length);
  const oneSided = (row: RowChange) =>
    action === "insert" ? row.after : action === "delete" ? row.before : [];
  const shown = (row: RowChange, side: "before" | "after", column: string) => {
    const cell = findNamed(row[side], column);
    return cell ? displayCell(cell) : null;
  };
</script>

<ul class="changes mirno-exact" aria-label={LABELS[action] ?? LABELS.update}>
  {#each listed as row, index (index)}
    <li>
      {#if row.key.length > 0}
        <p class="key">
          {#each row.key as { column, value } (column)}
            <span>{inert(column)} {exact(displayCell(value).text)}</span>
          {/each}
        </p>
      {/if}
      {#each oneSided(row) as { column, value } (column)}
        {const only = $derived(displayCell(value))}
        <p class="value">
          <span class="name">{inert(column)}</span>
          <span
            class={[
              "text",
              action === "delete" ? "before" : "after",
              only.kind === "null" && "null",
            ]}
          >
            {exact(only.text)}
          </span>
        </p>
      {/each}
      {#each action === "update" ? row.after : [] as { column } (column)}
        {const before = $derived(shown(row, "before", column))}
        {const after = $derived(shown(row, "after", column))}
        {const same = $derived(staysAsItIs(row, column))}
        <p class="value">
          <span class="name">{inert(column)}</span>
          <span class="pair">
            {#if same}
              <span class="text same">{exact(after?.text ?? "")}</span>
              <span class="hint">stays the same</span>
            {:else}
              <span class="mirno-sr-only">from</span>
              <span class={["text", "before", before?.kind === "null" && "null"]}>
                {exact(before?.text ?? "")}
              </span>
              <span class="arrow" aria-hidden="true"><ArrowRight size={14} /></span>
              <span class="mirno-sr-only">to</span>
              <span class={["text", "after", after?.kind === "null" && "null"]}>
                {exact(after?.text ?? "")}
              </span>
              {#if differsOnlyInSpaces(row, column)}<span class="hint">
                  Only spaces differ
                </span>{/if}
            {/if}
          </span>
        </p>
      {/each}
    </li>
  {/each}
</ul>
{#if left > 0}
  <button type="button" class="m-btn quiet" onclick={() => (all = true)}>
    Show {pluralRows(left)} more
  </button>
{/if}

<style>
  .changes {
    margin: 0;
    padding: 0;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-panel);
    background: var(--mirno-surface);
    list-style: none;
  }
  li {
    display: grid;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-4);
  }
  li + li {
    border-top: 1px solid var(--mirno-rule);
  }
  p {
    margin: 0;
  }
  .key,
  .hint {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .key {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--mirno-space-3);
    font-family: var(--mirno-font-mono);
    overflow-wrap: anywhere;
  }
  .value {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--mirno-space-1) var(--mirno-space-4);
  }
  .name {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .pair {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--mirno-space-1) var(--mirno-space-2);
    min-width: 0;
  }
  .text {
    display: -webkit-box;
    max-width: 100%;
    overflow: hidden;
    font-family: var(--mirno-font-mono);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
    line-clamp: 4;
  }
  .before {
    color: var(--mirno-muted);
    text-decoration: line-through;
  }
  .after {
    padding: 0 var(--mirno-space-2);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-review-wash);
    font-weight: 700;
  }
  .null {
    font-style: italic;
  }
  .arrow {
    align-self: center;
    display: inline-flex;
    color: var(--mirno-muted);
  }
</style>
