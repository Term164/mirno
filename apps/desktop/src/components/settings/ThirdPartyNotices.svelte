<script lang="ts">
  /** Half a megabyte that few people open, so it is loaded when they do. */
  const load = () =>
    import("../../../../../THIRD_PARTY_NOTICES.txt?raw").then((file) => file.default);

  let text = $state<ReturnType<typeof load>>();
</script>

<details ontoggle={() => (text ??= load())}>
  <summary>Third-party notices</summary>
  {#if text}
    {#await text}
      <p role="status">Loading the notices.</p>
    {:then notices}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (it scrolls, also with the keyboard) -->
      <pre role="region" aria-label="Third-party notices" tabindex="0">{notices}</pre>
    {:catch}
      <p role="alert">
        The notices could not be loaded. The file THIRD_PARTY_NOTICES.txt in the app has them too.
      </p>
    {/await}
  {/if}
</details>

<style>
  summary {
    cursor: pointer;
    min-height: var(--mirno-hit);
    color: var(--mirno-accent);
    font-weight: 600;
  }
  p,
  pre {
    margin: 4px 0 0;
  }
  pre {
    max-height: 40vh;
    overflow: auto;
    padding: 8px;
    background: var(--mirno-canvas);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
