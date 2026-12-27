<script lang="ts">
  import { Info } from "@lucide/svelte";
  import type { SecretKind } from "../../lib/setup/secret-input";
  import { useSetup } from "../../lib/setup/context";

  interface Props {
    kind: SecretKind;
    /** What it is called where its field would be. */
    name: string;
  }

  let { kind, name }: Props = $props();

  const setup = useSetup();
</script>

{#if setup.dropsSecret(kind)}
  <p class="s-note">
    <Info size={14} aria-hidden="true" />
    <span>The saved {name} is removed when you save.</span>
  </p>
{/if}
