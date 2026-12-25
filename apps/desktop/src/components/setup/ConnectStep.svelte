<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import ChangeAccountSection from "./ChangeAccountSection.svelte";
  import CheckResults from "./CheckResults.svelte";
  import DatabaseSection from "./DatabaseSection.svelte";
  import EngineChoice from "./EngineChoice.svelte";
  import PasswordSection from "./PasswordSection.svelte";
  import SshSection from "./SshSection.svelte";
  import TlsSection from "./TlsSection.svelte";

  const setup = useSetup();
  const report = $derived(setup.checkSession.report);
  const seconds = Math.round(defaults.setup.checkDeadlineMs / 1000);
</script>

<section aria-labelledby="step-title">
  <h1 id="step-title">Connect to a database</h1>
  <EngineChoice />
</section>
<DatabaseSection />
{#if setup.values.engine !== "sqlite"}
  <PasswordSection />
  <ChangeAccountSection />
  <TlsSection />
  <SshSection />
{/if}

{#if setup.checkSession.checking}
  <p class="s-note" role="status">Connecting. This can take up to {seconds} seconds.</p>
{:else if setup.checkSession.error}
  <StateNotice
    tone="production"
    compact
    title="Mirno could not try the connection"
    body={setup.checkSession.error.message}
    live="alert"
  />
{:else if setup.wizard.holding && report}
  <section aria-label="What Mirno found">
    <CheckResults {report} fresh={setup.connectionReport !== null} accounts={false} />
  </section>
{/if}
