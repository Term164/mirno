<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { onMount } from "svelte";
  import { choicesFor, movedTo, type Choice } from "../grid/choices";
  import { once } from "../grid/once";
  import EditorFrame from "./EditorFrame.svelte";

  interface Props {
    column: string;
    /** One-based row number as shown in the grid. */
    row: number;
    text: string;
    /** The cell holds NULL now, which looks like an empty text in the field. */
    isNull: boolean;
    canBeNull: boolean;
    /** The only values the column takes besides NULL. */
    choices: readonly string[];
    edited: boolean;
    upwards: boolean;
    /** `returnFocus` is false when the person already went somewhere else. */
    onDone: (value: string | null, returnFocus: boolean) => void;
    onUndo: () => void;
    onCancel: (returnFocus: boolean) => void;
  }

  let {
    column,
    row,
    text,
    isNull,
    canBeNull,
    choices,
    edited,
    upwards,
    onDone,
    onUndo,
    onCancel,
  }: Props = $props();

  const uid = $props.id();
  const end = once();
  // The value when the editor opened. What the grid does meanwhile must not change it.
  // svelte-ignore state_referenced_locally
  const start: string | null = isNull ? null : text;
  let typed = $state(start ?? "");
  let touched = $state(false);
  let field = $state<HTMLInputElement>();
  let list = $state<HTMLUListElement>();

  // Everything can be seen until the person types. The value of the cell is not a search.
  const shown = $derived(choicesFor(choices, canBeNull, touched ? typed : ""));
  // svelte-ignore state_referenced_locally
  let active = $state(shown.findIndex((choice) => choice.value === start));

  onMount(() => {
    field?.focus({ preventScroll: true });
    field?.select();
  });

  $effect(() => {
    list?.children[active]?.scrollIntoView({ block: "nearest" });
  });

  function oninput(): void {
    touched = true;
    active = shown.length > 0 ? 0 : -1;
  }

  function onkeydown(event: KeyboardEvent): void {
    const next = movedTo(active, event.key, shown.length);
    if (next === null) return;
    event.preventDefault();
    active = next;
  }

  /** Closes the editor with a value. The one the cell has already is no edit. */
  function finish(value: string | null, returnFocus: boolean): void {
    if (value === start) onCancel(returnFocus);
    else onDone(value, returnFocus);
  }

  const pick = (choice: Choice): void => end(() => finish(choice.value, true));

  /** Enter without a value to pick leaves the editor open, so that nothing seems kept. */
  function onEnter(): void {
    const choice = shown[active];
    if (choice) pick(choice);
    else if (!touched) end(() => onCancel(true));
  }

  /**
   * Whoever goes elsewhere keeps a value that was typed in full, and nothing that was only near.
   * Closing the editor reports a lost focus too, when the list is gone, so it is read inside.
   */
  function onLeave(): void {
    end(() => {
      const exact = touched && shown.some((choice) => choice.value === typed);
      finish(exact ? typed : start, false);
    });
  }

  /** The focus stays in the field, which would otherwise be left before the click counts. */
  const keepFocus = (event: MouseEvent): void => event.preventDefault();
</script>

<EditorFrame
  {column}
  {row}
  {edited}
  {upwards}
  {end}
  {onEnter}
  {onLeave}
  {onUndo}
  onEscape={() => onCancel(true)}
  keys="Type to find a value. Enter picks it. Esc cancels."
  keysId="{uid}-keys"
  keysHidden
>
  <input
    bind:this={field}
    bind:value={typed}
    {oninput}
    {onkeydown}
    type="text"
    role="combobox"
    spellcheck="false"
    autocomplete="off"
    aria-label="New value"
    aria-autocomplete="list"
    aria-expanded="true"
    aria-controls="{uid}-list"
    aria-activedescendant={active >= 0 ? `${uid}-${active}` : undefined}
    aria-describedby="{uid}-keys"
    placeholder={isNull ? "NULL" : ""}
  />
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <ul
    bind:this={list}
    id="{uid}-list"
    role="listbox"
    aria-label="Values"
    class={[upwards && "upwards"]}
    style:max-height="{defaults.grid.editorMaxHeightPx}px"
    onmousedown={keepFocus}
  >
    {#each shown as choice, i (choice.key)}
      <!-- The keys for the list are those of the field, which keeps the focus. -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <li
        id="{uid}-{i}"
        role="option"
        aria-selected={i === active}
        class={[i === active && "active", choice.quiet && "quiet"]}
        onclick={() => pick(choice)}
      >
        <span>{choice.label}</span>
        {#if choice.value === start}<span class="now">now</span>{/if}
      </li>
    {/each}
  </ul>
  {#if shown.length === 0}
    <p role="status">No value matches. This column takes only the values of its list.</p>
  {/if}
</EditorFrame>

<style>
  input {
    box-sizing: border-box;
    flex: none;
    width: 100%;
    height: var(--mirno-row-height);
    margin: 0;
    padding: 0 var(--mirno-space-3);
    border: 0;
    border-radius: inherit;
    background: transparent;
    color: inherit;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  input::placeholder {
    font-style: italic;
  }
  input:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: -1px;
  }
  ul {
    margin: 0;
    padding: 4px;
    overflow: auto;
    overscroll-behavior: contain;
    list-style: none;
  }
  ul:empty {
    display: none;
  }
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--mirno-space-3);
    min-height: var(--mirno-hit);
    padding: 0 var(--mirno-space-2);
    border-radius: var(--mirno-radius-control);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  li:hover {
    background: var(--mirno-hover);
  }
  li.active {
    background: var(--mirno-selected);
  }
  li.quiet > span:first-child {
    font-style: italic;
    color: var(--mirno-muted);
  }
  .now {
    flex: none;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-sans);
  }
  p {
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
