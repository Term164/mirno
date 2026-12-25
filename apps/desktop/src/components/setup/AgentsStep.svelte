<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import AccessScriptView from "./AccessScriptView.svelte";
  import AgentsChoice from "./AgentsChoice.svelte";

  const setup = useSetup();
  const report = $derived(setup.connectionReport);
  const refused = $derived(
    setup.values.agentReads !== "never" && report?.agentAccess.kind === "refused"
      ? report.agentAccess
      : null,
  );
</script>

<section aria-labelledby="step-title">
  <h1 id="step-title">What may agents do here?</h1>
  <AgentsChoice labelledby="step-title" />
</section>

{#if refused && report}
  <section aria-label="The account agents would use">
    <StateNotice tone="review" compact title="Agents cannot use this account yet">
      <ul>
        {#each refused.reasons as reason (reason)}<li>{reason}</li>{/each}
      </ul>
      <p>You can use the connection yourself. Agents need an account that can only read.</p>
    </StateNotice>
    {#if setup.reportFresh}
      <AccessScriptView creates="a read-only account" script={report.accessScript} open />
    {:else}
      <!-- The script names the hidden columns, so it is written for the ones chosen now. -->
      <button
        type="button"
        class="m-btn script"
        disabled={setup.busy}
        onclick={() => void setup.check({ quietly: true })}
      >
        {setup.checkSession.checking ? "Connecting" : "Show a script for a read-only account"}
      </button>
    {/if}
  </section>
{/if}

<style>
  ul {
    margin: 0;
    padding-left: 18px;
    list-style: disc;
  }
  .script {
    justify-self: start;
  }
</style>
