<script lang="ts">
  interface Props {
    /** Pixel size of the mark box. At 16 or less the short side strokes are dropped. */
    size?: number;
    /** Fill the sun with currentColor for one-colour use. */
    monochrome?: boolean;
    title?: string | undefined;
  }

  let { size = 20, monochrome = false, title }: Props = $props();
  const compact = $derived(size <= 16);
</script>

<svg
  xmlns="http://www.w3.org/2000/svg"
  viewBox="0 0 32 32"
  fill="none"
  width={size}
  height={size}
  role={title ? "img" : undefined}
  aria-label={title}
  aria-hidden={title ? undefined : "true"}
  focusable="false"
>
  <path d="M9 17a7 7 0 0 1 14 0Z" fill={monochrome ? "currentColor" : "var(--mirno-sun)"} />
  <path
    d={compact ? "M3 23h26" : "M3 17h3m20 0h3M3 23h26"}
    stroke="currentColor"
    stroke-width="2.6"
    stroke-linecap="round"
  />
</svg>
