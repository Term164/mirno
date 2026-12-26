<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import CheckResults from "./CheckResults.svelte";

  const setup = useSetup();
  const report = $derived(setup.checkSession.report);
  const blocker = $derived(setup.checkBlocker);
  const seconds = Math.round(defaults.setup.checkDeadlineMs / 1000);
</script>

<section aria-labelledby="sec-check">
  <h2 id="sec-check">Connection test</h2>
  <p class="intro">
    Mirno connects with these settings and reads the table definitions. Nothing is saved or changed.
  </p>

  <div class="bar">
    <button
      type="button"
      class="m-btn"
      aria-disabled={blocker ? "true" : undefined}
      aria-describedby={blocker ? "check-blocker" : undefined}
      onclick={() => void setup.check()}
    >
      {setup.checkSession.checking ? "Testing" : "Test connection"}
    </button>
    {#if setup.checkSession.checking}
      <span class="progress" role="status">Connecting. This can take up to {seconds} seconds.</span>
    {:else if blocker}
      <span id="check-blocker" class="progress">{blocker}</span>
    {/if}
  </div>

  {#if setup.checkSession.error}
    <StateNotice
      tone="production"
      compact
      title="The test could not run"
      body={setup.checkSession.error.message}
      live="alert"
    />
  {/if}

  {#if report}<CheckResults {report} fresh={setup.reportFresh} />{/if}
</section>

<style>
  .intro {
    color: var(--mirno-muted);
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-3);
  }
  .progress {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
