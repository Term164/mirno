<script lang="ts">
  import AgentsChoice from "./AgentsChoice.svelte";
  import CheckSection from "./CheckSection.svelte";
  import ConnectionSection from "./ConnectionSection.svelte";
  import { useSetup } from "../../lib/setup/context";
  import OtherDatabases from "./OtherDatabases.svelte";
  import ServerSections from "./ServerSections.svelte";

  const setup = useSetup();
</script>

<!-- A stored connection: everything on one page. -->
<ConnectionSection />
<section aria-labelledby="sec-agents">
  <h2 id="sec-agents">What may agents do here?</h2>
  <AgentsChoice labelledby="sec-agents" />
</section>
<ServerSections />
<CheckSection />
{#if setup.values.engine === "postgres"}<OtherDatabases />{/if}
