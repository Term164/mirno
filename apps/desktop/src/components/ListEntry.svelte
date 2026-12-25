<script lang="ts">
  import type { Snippet } from "svelte";

  /** One line of a list in the rail: opens something, and says in small print where it belongs. */
  interface Props {
    title: string;
    meta: string;
    /** More about it, when the pointer rests on it. */
    hint: string;
    onOpen: () => void;
    /** What else can be done with it. */
    actions?: Snippet;
  }

  let { title, meta, hint, onOpen, actions }: Props = $props();
</script>

<li>
  <button type="button" title={hint} onclick={onOpen}>
    <span class="title">{title}</span>
    <span class="meta">{meta}</span>
  </button>
  {@render actions?.()}
</li>

<style>
  li {
    display: flex;
    align-items: center;
    border-radius: var(--mirno-radius-control);
  }
  li:hover {
    background: var(--mirno-hover);
  }
  button {
    display: flex;
    flex: 1;
    flex-direction: column;
    align-items: flex-start;
    min-width: 0;
    padding: 4px 8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    text-align: left;
  }
  .title {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
