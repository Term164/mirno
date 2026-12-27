<script lang="ts">
  import { useSetup } from "../../lib/setup/context";
  import CheckResults from "./CheckResults.svelte";
  import EngineChoice from "./EngineChoice.svelte";
  import ServerSections from "./ServerSections.svelte";

  const setup = useSetup();
  const report = $derived(setup.checkSession.report);
</script>

<section aria-labelledby="step-title">
  <h1 id="step-title">Connect to a database</h1>
  <EngineChoice />
</section>
<ServerSections />

{#if setup.wizard.holding && report && !setup.busy && !setup.checkSession.error}
  <section aria-label="What Mirno found">
    <CheckResults {report} fresh={setup.connectionReport !== null} accounts={false} />
  </section>
{/if}
