<script lang="ts">
  import { ChevronRight } from "@lucide/svelte";

  interface Props {
    title: string;
    note?: string;
    busy?: boolean;
    onChoose: () => void;
  }

  let { title, note, busy = false, onChoose }: Props = $props();
</script>

<button type="button" aria-disabled={busy} onclick={onChoose}>
  <span class="text">
    <span class="title">{title}</span>
    {#if note}<span class="note">{note}</span>{/if}
  </span>
  <ChevronRight size={16} aria-hidden="true" />
</button>

<style>
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--mirno-space-3);
    width: 100%;
    padding: var(--mirno-space-4);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  button:hover {
    background: var(--mirno-hover);
  }
  button[aria-disabled="true"] {
    cursor: progress;
  }
  button :global(svg) {
    flex: none;
    color: var(--mirno-muted);
  }
  .text {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .title {
    font-size: var(--mirno-text-chat);
    line-height: var(--mirno-leading-chat);
    font-weight: 600;
  }
  .note {
    color: var(--mirno-muted);
  }
</style>
