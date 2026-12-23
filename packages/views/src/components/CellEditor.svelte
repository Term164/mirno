<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { onMount } from "svelte";
  import { inert } from "../format/inert";
  import { isComposing } from "../keys";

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
  let element = $state<HTMLDivElement>();
  let field = $state<HTMLTextAreaElement>();
  // The value when the editor opened. What the grid does meanwhile must not change what is typed.
  // svelte-ignore state_referenced_locally
  const start = text;
  let typed = $state(start);
  let done = false;

  onMount(() => {
    field?.focus({ preventScroll: true });
    field?.select();
  });

  /** Taking the field away can report that it lost focus, so only the first end counts. */
  function end(how: () => void): void {
    if (done) return;
    done = true;
    how();
  }

  /** An untouched field changes nothing, also where it is empty because the cell is NULL. */
  function finish(returnFocus: boolean): void {
    end(() => (typed === start ? onCancel(returnFocus) : onDone(typed, returnFocus)));
  }

  function onkeydown(event: KeyboardEvent): void {
    // The grid around the editor and the window have keys of their own.
    event.stopPropagation();
    if (isComposing(event)) return;
    if (event.key === "Escape") {
      event.preventDefault();
      end(() => onCancel(true));
    } else if (event.key === "Enter" && !event.shiftKey && event.target === field) {
      event.preventDefault();
      finish(true);
    }
  }

  function onfocusout(event: FocusEvent): void {
    if (event.relatedTarget instanceof Node && element?.contains(event.relatedTarget)) return;
    finish(false);
  }

  /** A click beside the field that takes the focus would end the edit before anything is chosen. */
  const keepFocus = (event: MouseEvent): void => event.preventDefault();
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  bind:this={element}
  class={["editor", upwards && "upwards"]}
  role="group"
  aria-label="Edit {inert(column)}, row {row}"
  data-cell-editor
  {onkeydown}
  {onfocusout}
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
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="foot" onmousedown={keepFocus}>
    {#if canBeNull && !isNull}
      <button type="button" onclick={() => end(() => onDone(null, true))}> Set to NULL </button>
    {/if}
    {#if isText && isNull}
      <button type="button" onclick={() => end(() => onDone("", true))}> Set to empty text </button>
    {/if}
    {#if edited}
      <button type="button" onclick={() => end(onUndo)}> Undo edit </button>
    {/if}
    <span id="{uid}-keys" class="keys">
      Enter keeps the edit. Esc cancels. {isText ? "Shift+Enter starts a new line." : ""}
    </span>
  </div>
</div>

<style>
  .editor {
    box-sizing: border-box;
    width: 100%;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--mirno-review);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    user-select: text;
  }
  .editor.upwards {
    flex-direction: column-reverse;
  }
  .editor.upwards .foot {
    border-top: 0;
    border-bottom: 1px solid var(--mirno-rule);
  }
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
    color: var(--mirno-muted);
    font-style: italic;
    opacity: 1;
  }
  textarea:focus-visible,
  button:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: -1px;
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-1) var(--mirno-space-2);
    padding: var(--mirno-space-1) var(--mirno-space-2);
    border-top: 1px solid var(--mirno-rule);
  }
  button {
    min-height: var(--mirno-hit);
    padding: 0 var(--mirno-space-2);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font: inherit;
    white-space: nowrap;
    cursor: pointer;
  }
  button:hover {
    background: var(--mirno-hover);
  }
  .keys {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
