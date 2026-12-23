<script lang="ts">
  import { SPLIT_STEP_PX } from "../lib/layout";
  interface Props {
    /** Which pane the splitter resizes. The handle sits on its inner edge. */
    pane: "rail" | "agent";
    label: string;
    value: number;
    min: number;
    max: number;
    /** Pixel position of the handle's centre line from the left edge of the window. */
    position: number;
    onChange: (next: number) => void;
  }

  let { pane, label, value, min, max, position, onChange }: Props = $props();

  const direction = $derived(pane === "rail" ? 1 : -1);

  function onPointerDown(event: PointerEvent): void {
    event.preventDefault();
    const handle = event.currentTarget as HTMLElement;
    handle.setPointerCapture(event.pointerId);
    const startX = event.clientX;
    const startValue = value;
    const move = (e: PointerEvent) => onChange(startValue + (e.clientX - startX) * direction);
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  }

  function onKeyDown(event: KeyboardEvent): void {
    const step = event.shiftKey ? SPLIT_STEP_PX.large : SPLIT_STEP_PX.normal;
    // Arrow keys move the visible edge, so for the agent pane left means wider.
    if (event.key === "ArrowLeft") onChange(value - step * direction);
    else if (event.key === "ArrowRight") onChange(value + step * direction);
    else if (event.key === "Home") onChange(min);
    else if (event.key === "End") onChange(max);
    else return;
    event.preventDefault();
  }
</script>

<div
  class="splitter"
  role="slider"
  aria-orientation="vertical"
  aria-label={label}
  aria-valuenow={Math.round(value)}
  aria-valuemin={min}
  aria-valuemax={max}
  tabindex="0"
  style:left="{position - 4}px"
  onpointerdown={onPointerDown}
  onkeydown={onKeyDown}
></div>

<style>
  .splitter {
    position: absolute;
    top: 0;
    bottom: var(--status-h, 24px);
    width: 9px;
    z-index: var(--mirno-z-handle);
    cursor: col-resize;
    touch-action: none;
  }
  .splitter::after {
    content: "";
    position: absolute;
    left: 4px;
    top: 0;
    bottom: 0;
    width: 1px;
    background: transparent;
    transition: background var(--mirno-duration-hover);
  }
  .splitter:hover::after {
    background: var(--mirno-accent);
    width: 2px;
    left: 3px;
  }
  .splitter:focus-visible {
    outline: none;
  }
  .splitter:focus-visible::after {
    background: var(--mirno-focus);
    width: 2px;
    left: 3px;
  }
</style>
