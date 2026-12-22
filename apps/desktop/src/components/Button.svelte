<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    variant?: "neutral" | "primary";
    type?: "button" | "submit";
    onclick?: (event: MouseEvent) => void;
    disabled?: boolean;
    children: Snippet;
  }

  let {
    variant = "neutral",
    type = "button",
    onclick,
    disabled = false,
    children,
  }: Props = $props();
</script>

<button {type} class="button" data-variant={variant} {disabled} {onclick}>
  {@render children()}
</button>

<style>
  .button {
    justify-self: start;
    min-height: 28px;
    padding: 0 12px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    font-weight: 600;
  }
  .button[data-variant="primary"] {
    border-color: var(--mirno-accent);
    background: var(--mirno-accent);
    color: var(--mirno-on-accent);
  }
</style>
