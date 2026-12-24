<script lang="ts">
  import Bottom from "./sections/Bottom.svelte";
  import Top from "./sections/Top.svelte";
</script>

<svelte:head>
  <title>Page not found · Mirno</title>
  <meta name="robots" content="noindex" />
</svelte:head>

<div class="sea" data-theme="dark"><Top /></div>
<main id="content" tabindex="-1" class="wide section stack">
  <h1>There is no page here.</h1>
  <p>The address may be old or misspelt. <a href="/">Go to the start</a></p>
</main>
<Bottom />

<style>
  main {
    outline: none;
  }
  h1 {
    font-size: clamp(40px, 5vw, 64px);
    line-height: 1.05;
    letter-spacing: var(--mirno-tracking-section);
  }
</style>
