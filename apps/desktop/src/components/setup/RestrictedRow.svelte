<script lang="ts">
  import { CircleAlert, X } from "@lucide/svelte";
  import { type RestrictedRow } from "../../lib/setup/form";
  import { useSetup } from "../../lib/setup/context";

  interface Props {
    row: RestrictedRow;
    index: number;
    onRemove: () => void;
  }

  let { row, index, onRemove }: Props = $props();

  const setup = useSetup();
  const tableProblem = $derived(setup.fields.of(`restricted.${row.key}.table`));
  const columnProblem = $derived(setup.fields.of(`restricted.${row.key}.column`));
</script>

<li>
  <div class="cell">
    <label for="restricted-{row.key}-table">Table</label>
    <input
      id="restricted-{row.key}-table"
      class="m-input"
      type="text"
      autocomplete="off"
      spellcheck="false"
      aria-invalid={tableProblem ? true : undefined}
      aria-describedby={tableProblem ? `restricted-${row.key}-table-error` : undefined}
      bind:value={row.table}
      onblur={() => setup.fields.leave(`restricted.${row.key}.table`)}
    />
    {#if tableProblem}
      <p id="restricted-{row.key}-table-error" class="error">
        <CircleAlert size={14} aria-hidden="true" /><span>{tableProblem}</span>
      </p>
    {/if}
  </div>
  <div class="cell">
    <label for="restricted-{row.key}-column">Column</label>
    <input
      id="restricted-{row.key}-column"
      class="m-input"
      type="text"
      autocomplete="off"
      spellcheck="false"
      aria-invalid={columnProblem ? true : undefined}
      aria-describedby={columnProblem ? `restricted-${row.key}-column-error` : undefined}
      bind:value={row.column}
      onblur={() => setup.fields.leave(`restricted.${row.key}.column`)}
    />
    {#if columnProblem}
      <p id="restricted-{row.key}-column-error" class="error">
        <CircleAlert size={14} aria-hidden="true" /><span>{columnProblem}</span>
      </p>
    {/if}
  </div>
  <button
    type="button"
    class="m-btn small drop"
    aria-label="Remove restriction {index + 1}"
    onclick={onRemove}
  >
    <X size={16} aria-hidden="true" />
  </button>
</li>

<style>
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto;
    gap: var(--mirno-space-2);
    align-items: start;
  }
  .cell {
    display: grid;
    gap: 4px;
    min-width: 0;
  }
  label {
    font-weight: 600;
  }
  .drop {
    margin-top: 24px;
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
