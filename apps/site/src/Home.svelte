<script lang="ts">
  import { address, sourceIsPublic } from "./links";
  import Agents from "./sections/Agents.svelte";
  import Around from "./sections/Around.svelte";
  import Bottom from "./sections/Bottom.svelte";
  import Build from "./sections/Build.svelte";
  import Documents from "./sections/Documents.svelte";
  import Evidence from "./sections/Evidence.svelte";
  import Hero from "./sections/Hero.svelte";
  import Review from "./sections/Review.svelte";
  import Targets from "./sections/Targets.svelte";
  import Top from "./sections/Top.svelte";
  import Works from "./sections/Works.svelte";

  const title = "Mirno: make production less scary";
  const description =
    "An open-source desktop client for PostgreSQL, MySQL and SQLite. Ask with the coding agent you already use, see the SQL, and review the exact rows of a change before you approve it.";
</script>

<svelte:head>
  <title>{title}</title>
  <meta name="description" content={description} />
  <link rel="canonical" href="{address}/" />
  <meta property="og:type" content="website" />
  <meta property="og:url" content="{address}/" />
  <meta property="og:title" content={title} />
  <meta property="og:description" content={description} />
  <meta property="og:image" content="{address}/share.png" />
  <meta property="og:image:alt" content="Mirno. Make production less scary." />
  <meta name="twitter:card" content="summary_large_image" />
</svelte:head>

<div class="sea" data-theme="dark"><Top /></div>
<main id="content" tabindex="-1">
  <Hero />
  <Targets />
  <Evidence />
  <Around />
  <Review />
  <Agents />
  <Works />
  {#if sourceIsPublic}
    <Build />
    <Documents />
  {/if}
</main>
<Bottom />

<style>
  main {
    outline: none;
  }
</style>
