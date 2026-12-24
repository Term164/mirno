<script lang="ts">
  import { Tooltip } from "bits-ui";
  import type { Component } from "svelte";

  interface Props {
    icon: Component<{ size?: number; "aria-hidden"?: "true" | undefined }>;
    label: string;
    /** Keyboard shortcut shown in the tooltip, already formatted. */
    shortcut?: string | undefined;
    onclick?: (event: MouseEvent) => void;
    disabled?: boolean;
    pressed?: boolean | undefined;
    expanded?: boolean | undefined;
    size?: number;
  }

  let {
    icon: Icon,
    label,
    shortcut,
    onclick,
    disabled = false,
    pressed,
    expanded,
    size = 16,
  }: Props = $props();
</script>

<Tooltip.Root>
  <Tooltip.Trigger>
    {#snippet child({ props })}
      <button
        {...props}
        type="button"
        class="icon-btn"
        aria-label={label}
        aria-pressed={pressed}
        aria-expanded={expanded}
        {disabled}
        {onclick}
      >
        <Icon {size} aria-hidden="true" />
      </button>
    {/snippet}
  </Tooltip.Trigger>
  <Tooltip.Portal>
    <Tooltip.Content role="tooltip" class="mirno-tooltip" sideOffset={6}>
      {label}{#if shortcut}<span class="kbd"> · {shortcut}</span>{/if}
    </Tooltip.Content>
  </Tooltip.Portal>
</Tooltip.Root>

<style>
  .icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--mirno-row-height);
    height: var(--mirno-row-height);
    flex: none;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: transparent;
    color: var(--mirno-muted);
  }
  .icon-btn:hover:not(:disabled) {
    transition:
      background var(--mirno-duration-hover),
      color var(--mirno-duration-hover);
    background: var(--mirno-hover);
    color: var(--mirno-ink);
  }
  .icon-btn[aria-pressed="true"] {
    background: var(--mirno-selected);
    color: var(--mirno-ink);
  }
  .icon-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .kbd {
    opacity: 0.85;
    font-family: var(--mirno-font-mono);
  }
</style>
