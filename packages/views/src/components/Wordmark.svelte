<script lang="ts">
  import Mark from "./Mark.svelte";

  interface Props {
    /** Font size of the wordmark in pixels. The mark box is 1.15 times this. */
    size?: number;
    monochrome?: boolean;
    /** Show only the mark, for compact chrome. */
    markOnly?: boolean;
  }

  let { size = 22, monochrome = false, markOnly = false }: Props = $props();
</script>

<span class="wordmark" style:font-size="{size}px" role="img" aria-label="mirno">
  <Mark size={Math.round(size * 1.15)} {monochrome} />
  {#if !markOnly}
    <span class="word" aria-hidden="true">mirno</span>
  {/if}
</span>

<style>
  .wordmark {
    display: inline-flex;
    align-items: center;
    gap: 0.18em;
    color: var(--mirno-ink);
    line-height: 1;
  }
  .word {
    font-family: var(--mirno-font-display);
    font-weight: 700;
    letter-spacing: var(--mirno-tracking-display);
  }
</style>
