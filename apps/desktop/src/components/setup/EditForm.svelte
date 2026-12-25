<script lang="ts">
  import { useSetup } from "../../lib/setup/context";
  import AgentsChoice from "./AgentsChoice.svelte";
  import ChangeAccountSection from "./ChangeAccountSection.svelte";
  import CheckSection from "./CheckSection.svelte";
  import ConnectionSection from "./ConnectionSection.svelte";
  import DatabaseSection from "./DatabaseSection.svelte";
  import PasswordSection from "./PasswordSection.svelte";
  import SshSection from "./SshSection.svelte";
  import TlsSection from "./TlsSection.svelte";

  const setup = useSetup();
</script>

<!-- A stored connection: everything on one page. -->
<ConnectionSection />
<section aria-labelledby="sec-agents">
  <h2 id="sec-agents">What may agents do here?</h2>
  <AgentsChoice labelledby="sec-agents" />
</section>
<DatabaseSection />
{#if setup.values.engine !== "sqlite"}
  <PasswordSection />
  <ChangeAccountSection />
  <TlsSection />
  <SshSection />
{/if}
<CheckSection />
