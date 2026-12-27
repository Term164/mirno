<script lang="ts">
  import { download, repositoryUrl, sourceIsPublic } from "../links";
  import Horizon from "../parts/Horizon.svelte";
  import Shot from "../parts/Shot.svelte";
</script>

<div class="sea" data-theme="dark">
  <div class="wide text">
    <h1>Make production less scary.</h1>
    <p class="lead">
      Mirno is an open-source desktop client for PostgreSQL, MySQL and SQLite. Ask with the coding
      agent you already use. See the SQL, check the rows and decide what changes.
    </p>
    <div class="actions">
      {#if download}
        <a class="main" href={download.url}>Download Mirno</a>
        <a class="other" href={repositoryUrl}>View on GitHub</a>
      {:else if sourceIsPublic}
        <a class="main" href={repositoryUrl}>View on GitHub</a>
        <a class="other" href="#build">Build it from source</a>
      {:else}
        <a class="main" href="#review">See how a change is reviewed</a>
        <a class="other" href="#works">What works today</a>
      {/if}
    </div>
    <p class="state">
      {#if download}
        Version {download.version}, in early development. For Macs with Apple silicon and
        {download.system}.
      {:else}
        In early development, for macOS.
        {sourceIsPublic
          ? "There are no downloads yet, so you build it from source."
          : "There are no downloads yet."}
      {/if}
    </p>
  </div>
  <Horizon />
</div>
<div class="shore">
  <div class="wide">
    <Shot
      name="gain"
      narrow
      first
      drawn="(min-width: 1296px) 1200px, 100vw"
      alt="Mirno with the conversation on the right: Slovenia gained 19 signups, from 48 to 67. In the middle are the SQL that answered it, the button Run on Production, a bar chart of the change in each country and the label Production, Read only."
      caption="A question to Production, and the SQL that answered it. Sample data and a simulated agent."
    />
  </div>
</div>

<style>
  .text {
    padding-block: clamp(40px, 7vw, 104px) 72px;
  }
  h1 {
    max-width: 9.6em;
    font-size: clamp(40px, 6vw, 80px);
    line-height: 1.02;
    letter-spacing: var(--mirno-tracking-display);
  }
  .lead {
    margin-top: var(--mirno-space-5);
    font-size: 20px;
    line-height: 30px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2) 28px;
    margin-top: var(--mirno-space-6);
  }
  .actions a {
    display: inline-flex;
    align-items: center;
    min-height: 48px;
    font-size: 16px;
    font-weight: 600;
  }
  .main {
    padding: 0 var(--mirno-space-5);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-accent);
    color: var(--mirno-on-accent);
    text-decoration: none;
  }
  .main:hover {
    filter: brightness(0.93);
    transition: filter var(--mirno-duration-hover);
  }
  .state {
    margin-top: 20px;
    color: var(--mirno-muted);
    font-size: 16px;
    line-height: 24px;
  }
  .shore {
    padding-top: 56px;
    background: linear-gradient(var(--mirno-deep-water) 62%, var(--site-ground) 62%);
  }
  @media (max-width: 767px) {
    .text {
      padding-block: 28px var(--mirno-space-6);
    }
    h1 {
      font-size: clamp(40px, 12vw, 48px);
    }
    .lead {
      font-size: 18px;
      line-height: 28px;
    }
    .shore {
      padding-top: 28px;
    }
  }
</style>
