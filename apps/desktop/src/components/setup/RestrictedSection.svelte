<script lang="ts">
  import { CircleAlert, Plus } from "@lucide/svelte";
  import { useSetup } from "../../lib/setup/context";
  import RestrictedRow from "./RestrictedRow.svelte";

  const setup = useSetup();
  const rows = $derived(setup.values.restricted);
  const full = $derived(rows.length >= setup.limits.restrictedColumnsMax);
  const listProblem = $derived(setup.fields.of("restricted"));

  async function add(): Promise<void> {
    setup.addRestricted();
    await Promise.resolve();
    const last = rows.at(-1);
    if (last) document.getElementById(`restricted-${last.key}-table`)?.focus();
  }

  async function remove(key: number, index: number): Promise<void> {
    setup.removeRestricted(key);
    await Promise.resolve();
    const next = setup.values.restricted[Math.min(index, setup.values.restricted.length - 1)];
    const target = next ? document.getElementById(`restricted-${next.key}-table`) : null;
    (target ?? document.getElementById("restricted-add"))?.focus();
  }
</script>

<section aria-labelledby="sec-restricted">
  <h2 id="sec-restricted">Restricted columns</h2>
  <p class="intro">
    The values of these columns never reach agents or other tools. Name each one by its table and
    column.
  </p>

  {#if rows.length > 0}
    <ul class="rows">
      {#each rows as row, index (row.key)}
        <RestrictedRow {row} {index} onRemove={() => void remove(row.key, index)} />
      {/each}
    </ul>
  {/if}

  {#if listProblem}
    <p class="error"><CircleAlert size={14} aria-hidden="true" /><span>{listProblem}</span></p>
  {/if}

  <div class="add">
    <button
      id="restricted-add"
      type="button"
      class="m-btn"
      disabled={full}
      onclick={() => void add()}
    >
      <Plus size={16} aria-hidden="true" /> Add a column
    </button>
    <span class="count" role="status">
      {rows.length} of {setup.limits.restrictedColumnsMax} used
    </span>
  </div>
</section>

<style>
  .intro {
    color: var(--mirno-muted);
  }
  .rows {
    display: grid;
    gap: var(--mirno-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .add {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-3);
  }
  .count {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .error {
    display: flex;
    gap: 6px;
    color: var(--mirno-production);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .error :global(svg) {
    flex: none;
    margin-top: 1px;
  }
</style>
