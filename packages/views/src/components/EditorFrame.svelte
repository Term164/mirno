<script lang="ts">
  import type { Snippet } from "svelte";
  import { inert } from "../format/inert";
  import { isComposing } from "../keys";

  interface Props {
    column: string;
    /** One-based row number as shown in the grid. */
    row: number;
    /** The cell was edited before, so the edit can be undone. */
    edited: boolean;
    /** It opens upwards, so its field is the lowest part and stays on the cell. */
    upwards: boolean;
    /** Runs the first of the ends below and no other. */
    end: (how: () => void) => void;
    /** Enter in the field. */
    onEnter: () => void;
    /** The person went somewhere else. */
    onLeave: () => void;
    onEscape: () => void;
    onUndo: () => void;
    /** What the keys do, and the id that the field is described by. */
    keys: string;
    keysId: string;
    /** Only a screen reader says the keys, where the look of the editor says enough. */
    keysHidden?: boolean;
    children: Snippet;
    /** Buttons for values that cannot be typed. */
    actions?: Snippet;
  }

  let {
    column,
    row,
    edited,
    upwards,
    end,
    onEnter,
    onLeave,
    onEscape,
    onUndo,
    keys,
    keysId,
    keysHidden = false,
    children,
    actions,
  }: Props = $props();

  let element = $state<HTMLDivElement>();

  function onkeydown(event: KeyboardEvent): void {
    // The grid around the editor and the window have keys of their own.
    event.stopPropagation();
    if (isComposing(event)) return;
    if (event.key === "Escape") {
      event.preventDefault();
      end(onEscape);
    } else if (
      event.key === "Enter" &&
      !event.shiftKey &&
      !(event.target instanceof HTMLButtonElement)
    ) {
      event.preventDefault();
      onEnter();
    }
  }

  function onfocusout(event: FocusEvent): void {
    if (event.relatedTarget instanceof Node && element?.contains(event.relatedTarget)) return;
    onLeave();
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
  {@render children()}
  {#if keysHidden}
    <span id={keysId} class="mirno-sr-only">{keys}</span>
  {/if}
  {#if edited || actions || !keysHidden}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="foot" onmousedown={keepFocus}>
      {@render actions?.()}
      {#if edited}
        <button type="button" onclick={() => end(onUndo)}>Undo edit</button>
      {/if}
      {#if !keysHidden}
        <span id={keysId} class="keys">{keys}</span>
      {/if}
    </div>
  {/if}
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
  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-1) var(--mirno-space-2);
    padding: var(--mirno-space-1) var(--mirno-space-2);
    border-top: 1px solid var(--mirno-rule);
  }
  .foot :global(button) {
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
  .foot :global(button:hover) {
    background: var(--mirno-hover);
  }
  .foot :global(button:focus-visible) {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: -1px;
  }
  .keys {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
