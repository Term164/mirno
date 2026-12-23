<script lang="ts">
  import { FIXTURE_NAMES, FIXTURE_TITLES } from "./fixtures";

  let { unknown = null }: { unknown?: string | null } = $props();
</script>

<main class="mirno-view gallery">
  <h1>Mirno states</h1>
  <p>
    Development only. Each link opens the whole window on an in-memory service with synthetic data.
  </p>
  {#if unknown}<p role="alert">There is no fixture called {unknown}.</p>{/if}
  <ul>
    {#each FIXTURE_NAMES as name (name)}
      <li><a href="?fixture={name}">{name}</a> <span>{FIXTURE_TITLES[name]}</span></li>
    {/each}
    <li>
      <a href="?fixture=review">review</a>
      <span>The review window with a change of three rows</span>
    </li>
    <li>
      <a href="?fixture=components">components</a>
      <span>Shared views on their own, including a one million row grid</span>
    </li>
  </ul>
</main>

<style>
  .gallery {
    max-width: 720px;
    margin: 0 auto;
    padding: 32px 24px;
    min-height: 100%;
    background: var(--mirno-canvas);
    color: var(--mirno-ink);
  }
  h1 {
    font-size: 20px;
  }
  ul {
    padding: 0;
    list-style: none;
    display: grid;
    gap: 8px;
  }
  a {
    font-weight: 700;
    color: var(--mirno-accent);
    margin-right: 8px;
  }
  span {
    color: var(--mirno-muted);
  }
</style>
