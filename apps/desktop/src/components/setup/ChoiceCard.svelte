<script lang="ts">
  import type { Snippet } from "svelte";

  /** One answer of a question, with a sentence about what it means. */
  interface Props {
    /** The question the answer belongs to. */
    name: string;
    title: string;
    note: string;
    checked: boolean;
    onChoose: () => void;
    /** What else to decide about this answer. */
    children?: Snippet;
  }

  let { name, title, note, checked, onChoose, children }: Props = $props();
  const id = $props.id();
</script>

<div class={["card", checked && "chosen"]}>
  <label>
    <input
      type="radio"
      {name}
      {checked}
      aria-labelledby="{id}-title"
      aria-describedby="{id}-note"
      onchange={onChoose}
    />
    <span class="text">
      <span class="title" id="{id}-title">{title}</span>
      <span class="note" id="{id}-note">{note}</span>
    </span>
  </label>
  {#if children}<div class="more">{@render children()}</div>{/if}
</div>

<style>
  .card {
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
  }
  .card:hover {
    background: var(--mirno-header-fill);
  }
  .chosen,
  .chosen:hover {
    border-color: var(--mirno-accent);
    box-shadow: inset 0 0 0 1px var(--mirno-accent);
    background: var(--mirno-surface);
  }
  label {
    display: flex;
    align-items: flex-start;
    gap: var(--mirno-space-3);
    padding: var(--mirno-space-3);
    cursor: pointer;
  }
  input {
    flex: none;
    margin: 4px 0 0;
  }
  .text {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .title {
    font-weight: 600;
  }
  .note {
    color: var(--mirno-muted);
  }
  .more:not(:empty) {
    padding: 0 var(--mirno-space-3) var(--mirno-space-2) calc(var(--mirno-space-3) * 2 + 13px);
  }
</style>
