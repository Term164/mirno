<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { onMount } from "svelte";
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
    /** Only a text can be empty without being NULL, or have more than one line. */
    isText: boolean;
    /** The cell was edited before, so the edit can be undone. */
    edited: boolean;
    /** It opens upwards, so its field is the lowest part and stays on the cell. */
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
    isText,
    edited,
    upwards,
    onDone,
    onUndo,
    onCancel,
  }: Props = $props();

  const uid = $props.id();
  const end = once();
  let field = $state<HTMLTextAreaElement>();
  // The value when the editor opened. What the grid does meanwhile must not change what is typed.
  // svelte-ignore state_referenced_locally
  const start = text;
  let typed = $state(start);

  onMount(() => {
    field?.focus({ preventScroll: true });
    field?.select();
  });

  /** An untouched field changes nothing, also where it is empty because the cell is NULL. */
  function finish(returnFocus: boolean): void {
    end(() => (typed === start ? onCancel(returnFocus) : onDone(typed, returnFocus)));
  }
</script>

<EditorFrame
  {column}
  {row}
  {edited}
  {upwards}
  {end}
  {onUndo}
  onEnter={() => finish(true)}
  onLeave={() => finish(false)}
  onEscape={() => onCancel(true)}
  keys="Enter keeps the edit. Esc cancels. {isText ? 'Shift+Enter starts a new line.' : ''}"
  keysId="{uid}-keys"
>
  <textarea
    bind:this={field}
    bind:value={typed}
    rows={typed.split("\n").length}
    spellcheck="false"
    autocomplete="off"
    aria-label="New value"
    aria-describedby="{uid}-keys"
    placeholder={isNull ? "NULL" : ""}
    style:max-height="{defaults.grid.editorMaxHeightPx}px"></textarea>
  {#snippet actions()}
    {#if canBeNull && !isNull}
      <button type="button" onclick={() => end(() => onDone(null, true))}>Set to NULL</button>
    {/if}
    {#if isText && isNull}
      <button type="button" onclick={() => end(() => onDone("", true))}>Set to empty text</button>
    {/if}
  {/snippet}
</EditorFrame>

<style>
  textarea {
    box-sizing: border-box;
    width: 100%;
    min-height: var(--mirno-row-height);
    field-sizing: content;
    resize: vertical;
    margin: 0;
    padding: 4px var(--mirno-space-3);
    border: 0;
    border-radius: inherit;
    background: transparent;
    color: inherit;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    line-height: 18px;
    overflow-wrap: anywhere;
  }
  textarea::placeholder {
    font-style: italic;
  }
  textarea:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: -1px;
  }
</style>
