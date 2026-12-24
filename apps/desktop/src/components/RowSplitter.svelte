<script lang="ts">
  import { trackPointer } from "@mirno/views";
  import { SPLIT_STEP_PX } from "../lib/layout";

  interface Props {
    /** The element whose height the handle divides. */
    host: HTMLElement | undefined;
    label: string;
    /** Share of the host above the handle, from 0 to 1. */
    value: number;
    min: number;
    max: number;
    onChange: (next: number) => void;
  }

  let { host, label, value, min, max, onChange }: Props = $props();

  const clamp = (next: number): number => Math.min(max, Math.max(min, next));

  function onPointerDown(event: PointerEvent): void {
    if (!host) return;
    event.preventDefault();
    const frame = host;
    trackPointer(event, {
      onMove: (e) => {
        const { top, height } = frame.getBoundingClientRect();
        onChange(clamp((e.clientY - top + frame.scrollTop) / height));
      },
    });
  }

  function onKeyDown(event: KeyboardEvent): void {
    const height = host?.clientHeight ?? 0;
    if (height === 0) return;
    const step = (event.shiftKey ? SPLIT_STEP_PX.large : SPLIT_STEP_PX.normal) / height;
    if (event.key === "ArrowUp") onChange(clamp(value - step));
    else if (event.key === "ArrowDown") onChange(clamp(value + step));
    else if (event.key === "Home") onChange(min);
    else if (event.key === "End") onChange(max);
    else return;
    event.preventDefault();
  }
</script>

<!-- A separator with a value that can take the focus is a control. Svelte takes every separator for a line. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="hsplit"
  role="separator"
  aria-orientation="horizontal"
  aria-label={label}
  aria-valuenow={Math.round(value * 100)}
  aria-valuemin={Math.round(min * 100)}
  aria-valuemax={Math.round(max * 100)}
  tabindex="0"
  onpointerdown={onPointerDown}
  onkeydown={onKeyDown}
></div>

<style>
  .hsplit {
    flex: none;
    height: 9px;
    margin: -4px 0;
    z-index: var(--mirno-z-grip);
    cursor: row-resize;
    position: relative;
    touch-action: none;
  }
  .hsplit::after {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    top: 4px;
    height: 1px;
    background: var(--mirno-rule);
  }
  .hsplit:hover::after,
  .hsplit:focus-visible::after {
    height: 2px;
    top: 3px;
    background: var(--mirno-accent);
  }
  .hsplit:focus-visible {
    outline: none;
  }
</style>
