<script lang="ts">
  import { fileUrl, repositoryUrl, sourceIsPublic } from "../links";
  import Horizon from "../parts/Horizon.svelte";
</script>

<footer>
  <Horizon small />
  <div class="sea" data-theme="dark">
    <div class="wide">
      <div class="stack">
        <p>
          Mirno means “calmly” in Slovenian. Say MEER-no. It is named after the feeling we wanted
          when opening a production database.
        </p>
        <p class="quiet">This site sets no cookies and loads nothing from other hosts.</p>
      </div>
      <ul>
        {#if sourceIsPublic}
          <li><a href={repositoryUrl}>GitHub</a></li>
          <li><a href={fileUrl("SECURITY.md")}>Security</a></li>
          <li><a href={fileUrl("LICENSE")}>MIT licence</a></li>
        {/if}
        <li><a href="/THIRD_PARTY_NOTICES.txt">Work of others</a></li>
      </ul>
    </div>
  </div>
</footer>

<style>
  footer {
    margin-top: clamp(96px, 11vw, 160px);
  }
  .wide {
    display: grid;
    grid-template-columns: minmax(0, 7fr) minmax(0, 5fr);
    gap: var(--mirno-space-6) 72px;
    padding-block: 56px 64px;
  }
  .stack {
    gap: var(--mirno-space-4);
  }
  .quiet {
    font-size: 16px;
    line-height: 24px;
  }
  ul {
    display: flex;
    flex-wrap: wrap;
    align-content: start;
    gap: 0 var(--mirno-space-5);
  }
  a {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    color: var(--mirno-ink);
    font-size: 16px;
  }
  @media (max-width: 1023px) {
    .wide {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
