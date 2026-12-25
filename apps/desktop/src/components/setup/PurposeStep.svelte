<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import { checkSummary } from "../../lib/setup/text";
  import AccessScriptView from "./AccessScriptView.svelte";
  import EnvironmentChoice from "./EnvironmentChoice.svelte";
  import NameField from "./NameField.svelte";
  import ProjectField from "./ProjectField.svelte";

  const setup = useSetup();
  const report = $derived(setup.connectionReport);
  const unfit = $derived(
    setup.wizard.holding
      ? report?.steps.find((step) => step.step === "changeAccount" && step.status !== "passed")
      : undefined,
  );
</script>

<section aria-labelledby="step-title">
  <h1 id="step-title">What is this database?</h1>
  {#if report?.outcome === "connected"}
    <p class="found">{checkSummary(report)}</p>
  {:else}
    <p class="found">Mirno has not connected yet. You can check the connection later.</p>
  {/if}
  <EnvironmentChoice labelledby="step-title" />
</section>
<section aria-label="Name and project">
  <NameField />
  <ProjectField />
</section>
{#if setup.checkSession.error && setup.wizard.holding}
  <StateNotice
    tone="production"
    compact
    title="The account for changes was not checked"
    body={setup.checkSession.error.message}
    live="alert"
  />
{:else if unfit && report}
  <section aria-label="Account for changes">
    <StateNotice
      tone="review"
      compact
      title="The account for changes does not fit"
      body={unfit.message}
      live="status"
    />
    <AccessScriptView
      creates="an account for changes"
      script={report.changeScript}
      open={setup.reportFresh}
    />
  </section>
{/if}

<style>
  .found {
    color: var(--mirno-muted);
  }
</style>
