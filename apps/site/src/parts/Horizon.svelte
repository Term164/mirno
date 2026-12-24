<script lang="ts">
  /** The sun of the mark on a line across the page. "small" is for the end of the page. */
  let { small = false }: { small?: boolean } = $props();
</script>

<div class={["horizon", { small }]} aria-hidden="true">
  <span></span>
  <svg viewBox="0 0 200 100" focusable="false">
    <path d="M0 100a100 100 0 0 1 200 0Z" fill="var(--mirno-sun)" />
  </svg>
  <span class="after"></span>
</div>

<style>
  .horizon {
    --sun: clamp(88px, 21vw, 296px);
    /* From the sun to the edge of the page: the gutter, or what is beside the 1200 px, and 40 px. */
    --beside: calc(max(var(--site-gutter), 50% - 600px) + 40px);
    display: flex;
    align-items: flex-end;
    gap: clamp(14px, 2.2vw, 32px);
  }
  .small {
    --sun: clamp(64px, 9vw, 128px);
  }
  span {
    flex: 1;
    height: 2px;
    background: var(--mirno-ink);
  }
  .small span {
    background: var(--mirno-edge);
  }
  .after {
    flex: none;
    width: calc(var(--beside) - clamp(14px, 2.2vw, 32px));
  }
  svg {
    display: block;
    flex: none;
    width: var(--sun);
    height: auto;
  }
</style>
