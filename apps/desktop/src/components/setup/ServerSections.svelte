<script lang="ts">
  import { useSetup } from "../../lib/setup/context";
  import ChangeAccountSection from "./ChangeAccountSection.svelte";
  import DatabaseSection from "./DatabaseSection.svelte";
  import PasswordSection from "./PasswordSection.svelte";
  import SshSection from "./SshSection.svelte";
  import TlsSection from "./TlsSection.svelte";

  const setup = useSetup();
</script>

<!-- What it takes to reach the server comes first. The second account is for later. -->
<DatabaseSection />
{#if setup.values.engine !== "sqlite"}
  <PasswordSection />
  <SshSection />
  <TlsSection />
  <ChangeAccountSection />
{/if}
