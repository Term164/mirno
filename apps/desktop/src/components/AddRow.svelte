<script lang="ts">
  import type { NewRowColumn } from "@mirno/contracts";
  import { inert, isComposing } from "@mirno/views";
  import { onMount } from "svelte";
  import { useApp } from "../context";
  import { leftOut } from "../lib/state/new-row.svelte";
  import type { QueryTab } from "../lib/state/tabs.svelte";

  /** A form for one new row of the table in front. Nothing is saved until the row is approved. */
  interface Props {
    tab: QueryTab;
    columns: readonly NewRowColumn[];
  }

  let { tab, columns }: Props = $props();
  const app = useApp();
  const uid = $props.id();
  const row = $derived(tab.newRow);
  let form: HTMLFormElement;

  /** In a list, what is not a value of the column. */
  const LEFT_OUT = "left";
  const NULL = "null";
  const VALUE = "is:";

  const takesLines = (column: NewRowColumn): boolean =>
    column.columnType === "text" || column.columnType === "unknown" || column.columnType === "json";
  /** Leaving out a column with a default is not NULL, so NULL has to be said. */
  const saysNull = (column: NewRowColumn): boolean => column.nullable && column.hasDefault;

  onMount(() =>
    form.querySelector<HTMLElement>("input:enabled, textarea:enabled, select:enabled")?.focus(),
  );

  function typed(column: NewRowColumn, value: string): void {
    row.set(column.name, value === "" ? undefined : value);
  }

  function chosen(column: NewRowColumn, option: string): void {
    row.set(
      column.name,
      option === LEFT_OUT ? undefined : option === NULL ? null : option.slice(VALUE.length),
    );
  }

  function optionOf(column: NewRowColumn): string {
    const value = row.values.get(column.name);
    return value === undefined ? LEFT_OUT : value === null ? NULL : `${VALUE}${value}`;
  }

  function onkeydown(event: KeyboardEvent): void {
    if (isComposing(event)) return;
    if (event.key === "Enter" && !event.shiftKey && event.target instanceof HTMLTextAreaElement) {
      event.preventDefault();
      form.requestSubmit();
    }
    // What was typed is dropped by the button only.
    if (event.key === "Escape" && row.values.size === 0) {
      event.stopPropagation();
      row.discard();
    }
  }

  function onsubmit(event: SubmitEvent): void {
    event.preventDefault();
    void app.proposals.proposeRow(tab);
  }
</script>

{#snippet toggle(column: NewRowColumn, value: string | null, label: string)}
  {const on = $derived(row.values.get(column.name) === value)}
  <button
    type="button"
    class="set"
    aria-pressed={on}
    aria-label="{label} for {inert(column.name)}"
    onclick={() => row.set(column.name, on ? undefined : value)}
  >
    {label}
  </button>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form bind:this={form} aria-label="New row" {onsubmit} {onkeydown}>
  <div class="fields">
    {#each columns as column, index (column.name)}
      {const id = $derived(`${uid}-${index}`)}
      {const value = $derived(row.values.get(column.name))}
      <div class="field">
        <div class="head">
          <label for={id}>{inert(column.name)}</label>
          <span id="{id}-type" class="type">{inert(column.databaseType)}</span>
        </div>
        {#if column.choices.length > 0}
          <select
            {id}
            class="m-input"
            aria-describedby="{id}-type"
            value={optionOf(column)}
            onchange={(event) => chosen(column, event.currentTarget.value)}
          >
            <option value={LEFT_OUT}>{leftOut(column)}</option>
            {#each column.choices as choice (choice)}
              <option value="{VALUE}{choice}">
                {choice === "" ? "Empty text" : inert(choice)}
              </option>
            {/each}
            {#if saysNull(column)}<option value={NULL}>NULL</option>{/if}
          </select>
        {:else}
          {const placeholder = $derived(
            value === null ? "NULL" : value === "" ? "Empty text" : leftOut(column),
          )}
          {#if takesLines(column)}
            <textarea
              {id}
              class="m-input"
              rows="1"
              spellcheck="false"
              autocomplete="off"
              aria-describedby="{id}-type"
              {placeholder}
              value={value ?? ""}
              oninput={(event) => typed(column, event.currentTarget.value)}></textarea>
          {:else}
            <input
              {id}
              class="m-input"
              type="text"
              spellcheck="false"
              autocomplete="off"
              aria-describedby="{id}-type"
              disabled={column.columnType === "bytes"}
              {placeholder}
              value={value ?? ""}
              oninput={(event) => typed(column, event.currentTarget.value)}
            />
          {/if}
          <!-- Behind the field, and gone once something is typed, so Tab goes from field to field. -->
          {#if column.columnType !== "bytes" && !value}
            <div class="sets">
              {#if takesLines(column)}{@render toggle(column, "", "Empty text")}{/if}
              {#if saysNull(column)}{@render toggle(column, null, "NULL")}{/if}
            </div>
          {/if}
        {/if}
      </div>
    {/each}
  </div>
  <div class="end">
    {#if row.error}
      <p class="problem" role="alert">{row.error.message}</p>
    {:else}
      <p>Nothing is saved until you approve the row.</p>
    {/if}
    <button type="button" class="m-btn" disabled={row.proposing} onclick={() => row.discard()}>
      Cancel
    </button>
    <button
      type="submit"
      class="m-btn accent"
      disabled={row.proposing || row.values.size === 0}
      title={row.values.size === 0 ? "Give at least one column a value." : undefined}
    >
      Review row
    </button>
  </div>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    flex: 0 1 auto;
    min-height: 160px;
    /* The rows of the table stay in view below it. */
    max-height: 60%;
    padding: 8px 0 12px;
  }
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    align-items: start;
    gap: 12px 16px;
    min-height: 0;
    padding: 2px 20px 12px;
    overflow: auto;
  }
  .field {
    display: grid;
    grid-template: "head sets" auto "value value" auto / minmax(0, 1fr) auto;
    gap: 2px 8px;
  }
  .head {
    grid-area: head;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: var(--mirno-hit);
  }
  label {
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .type {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .m-input {
    grid-area: value;
    box-sizing: border-box;
    width: 100%;
    min-width: 0;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  textarea {
    /* One line stands where the text of a field stands. */
    padding-block: calc((var(--mirno-row-height) - 2px - 1lh) / 2);
    field-sizing: content;
    max-height: 120px;
    resize: none;
  }
  .m-input::placeholder {
    color: var(--mirno-muted);
    font-style: italic;
    opacity: 1;
  }
  .sets {
    grid-area: sets;
    display: flex;
    align-items: center;
  }
  /* Rarely needed, so they show for the field in use, and for as long as they are on. */
  .set {
    flex: none;
    min-height: var(--mirno-hit);
    padding: 0 4px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-accent);
    font-size: var(--mirno-text-meta);
    opacity: 0;
  }
  .field:hover .set,
  .field:focus-within .set,
  .set[aria-pressed="true"] {
    opacity: 1;
  }
  .set[aria-pressed="true"] {
    background: var(--mirno-selected);
    font-weight: 600;
  }
  .end {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 0 20px;
  }
  .end p {
    flex: 1 1 24ch;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .end .problem {
    color: var(--mirno-production);
    font-size: var(--mirno-text-ui);
  }
</style>
