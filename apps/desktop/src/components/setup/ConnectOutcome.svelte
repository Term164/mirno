<script lang="ts">
  import { CircleCheck, CircleX, TriangleAlert } from "@lucide/svelte";
  import { defaults } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import { checkSummary } from "../../lib/setup/text";

  /** How the last try to connect ended, beside the buttons that start one. */
  const setup = useSetup();
  const session = setup.checkSession;
  const report = $derived(setup.connectionReport);
  const seconds = Math.round(defaults.setup.checkDeadlineMs / 1000);
  const tone = $derived.by(() => {
    if (setup.wizard.connectedWell) return "success";
    return report?.outcome === "failed" ? "production" : "review";
  });
</script>

{#if session.checking}
  <p class="outcome" role="status">Connecting. This can take up to {seconds} seconds.</p>
{:else if session.error}
  <StateNotice
    tone="production"
    compact
    title="Mirno could not try the connection"
    body={session.error.message}
    live="alert"
  />
{:else if report}
  <!-- The window says this aloud when the check ends. -->
  <p class="outcome found" data-tone={tone}>
    {#if tone === "success"}<CircleCheck size={16} aria-hidden="true" />
    {:else if tone === "production"}<CircleX size={16} aria-hidden="true" />
    {:else}<TriangleAlert size={16} aria-hidden="true" />{/if}
    <span>{checkSummary(report)}</span>
  </p>
{:else if session.report}
  <p class="outcome">You changed the connection after the test.</p>
{/if}

<style>
  .outcome {
    display: flex;
    justify-content: flex-end;
    gap: var(--mirno-space-2);
    color: var(--mirno-muted);
  }
  .found {
    --tone: var(--mirno-review);
    color: inherit;
  }
  .found[data-tone="success"] {
    --tone: var(--mirno-success);
  }
  .found[data-tone="production"] {
    --tone: var(--mirno-production);
  }
  .found :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--tone);
  }
</style>
