<script lang="ts">
  import { roving } from "../roving";

  export interface GridMenuItem {
    label: string;
    /** The keys that do the same, as the person's platform writes them. */
    keys?: string;
    /** Starts a new group, with a line above it. */
    group?: boolean;
    run: () => void;
  }

  interface Props {
    /** Where the pointer was, in window coordinates. */
    x: number;
    y: number;
    label: string;
    items: readonly GridMenuItem[];
    onClose: () => void;
    /** The button that opened it. A press there is its own business. */
    opener?: HTMLElement | undefined;
  }

  let { x, y, label, items, onClose, opener }: Props = $props();

  let menu: HTMLElement;
  let left = $state(0);
  let top = $state(0);

  // Placed after it is measured, so it never hangs over the edge of the window.
  $effect(() => {
    const rect = menu.getBoundingClientRect();
    left = Math.max(0, Math.min(x, window.innerWidth - rect.width));
    top = Math.max(0, Math.min(y, window.innerHeight - rect.height));
    menu.querySelector<HTMLElement>('[role="menuitem"]')?.focus({ preventScroll: true });
  });

  $effect(() => {
    const away = (event: Event): void => {
      const { target } = event;
      if (target instanceof Node && (menu.contains(target) || opener?.contains(target))) return;
      onClose();
    };
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("resize", onClose);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("blur", onClose);
    };
  });

  function onKey(event: KeyboardEvent): void {
    if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      event.stopPropagation();
      onClose();
      return;
    }
    // The grid under the menu has keys of its own. None of them is meant while the menu is open.
    event.stopPropagation();
  }
</script>

<div
  bind:this={menu}
  class="menu"
  role="menu"
  tabindex="-1"
  aria-label={label}
  data-grid-ignore
  style:left="{left}px"
  style:top="{top}px"
  onkeydown={onKey}
  oncontextmenu={(event) => event.preventDefault()}
  {@attach roving({
    orientation: "vertical",
    wrap: true,
    selector: '[role="menuitem"]',
    onMove: () => undefined,
  })}
>
  {#each items as item (item.label)}
    {#if item.group}<div class="sep" role="separator"></div>{/if}
    <button
      type="button"
      role="menuitem"
      tabindex="-1"
      onclick={() => {
        onClose();
        item.run();
      }}
    >
      <span>{item.label}</span>
      {#if item.keys}<span class="keys">{item.keys}</span>{/if}
    </button>
  {/each}
</div>

<style>
  .menu {
    position: fixed;
    z-index: var(--mirno-z-float);
    display: flex;
    flex-direction: column;
    min-width: 220px;
    padding: 4px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-panel);
    background: var(--mirno-surface);
    box-shadow: var(--mirno-shadow-float);
    color: var(--mirno-ink);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
  }
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--mirno-space-4);
    min-height: var(--mirno-row-height);
    padding: 0 8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    white-space: nowrap;
    cursor: pointer;
  }
  button:hover,
  button:focus-visible {
    background: var(--mirno-selected);
    outline: none;
  }
  .keys {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .sep {
    height: 1px;
    margin: 4px 0;
    background: var(--mirno-rule);
  }
</style>
