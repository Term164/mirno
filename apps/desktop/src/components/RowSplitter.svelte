<script lang="ts">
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
    const handle = event.currentTarget as HTMLElement;
    handle.setPointerCapture(event.pointerId);
    const frame = host;
    const move = (e: PointerEvent) => {
      const { top, height } = frame.getBoundingClientRect();
      onChange(clamp((e.clientY - top) / height));
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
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

<div
  class="hsplit"
  role="slider"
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
