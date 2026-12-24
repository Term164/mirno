<script lang="ts">
  import Wordmark from "@mirno/views/wordmark";
  import { repositoryUrl, sourceIsPublic } from "../links";
</script>

<a class="skip" href="#content">Skip to the content</a>
<header class="wide">
  <a class="home" href="/" aria-label="Mirno, home"><Wordmark size={28} /></a>
  <nav aria-label="Site">
    <a class="spare" href="/#review">Reviewing a change</a>
    <a class="spare" href="/#works">What works</a>
    {#if sourceIsPublic}
      <a href="/#documents">Docs</a>
      <a href={repositoryUrl}>GitHub</a>
    {:else}
      <a href="/#agents">Agents</a>
    {/if}
  </nav>
</header>

<style>
  .skip {
    position: absolute;
    left: var(--site-gutter);
    top: -80px;
    z-index: 1;
    padding: 10px var(--mirno-space-4);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-accent);
    color: var(--mirno-on-accent);
    font-weight: 600;
  }
  .skip:focus {
    top: 12px;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0 var(--mirno-space-5);
    padding-block: 20px;
  }
  a {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
  }
  nav {
    display: flex;
    gap: var(--mirno-space-6);
  }
  nav a {
    color: var(--mirno-ink);
    font-size: 16px;
    font-weight: 500;
    text-decoration: none;
  }
  .home {
    text-decoration: none;
  }
  nav a:hover {
    color: var(--mirno-accent);
    text-decoration: underline;
  }
  @media (max-width: 767px) {
    header {
      padding-block: var(--mirno-space-3);
    }
    nav {
      gap: 20px;
    }
    .spare {
      display: none;
    }
  }
</style>
