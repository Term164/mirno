<script lang="ts">
  import type { Provider } from "@mirno/contracts";

  /** Whether what a person allows leaves the device. It stands wherever a question can be asked. */
  let { provider }: { provider: Provider } = $props();
</script>

{#if provider.leavesDevice}
  <strong>Data you allow leaves this device through {provider.name}.</strong>
{:else}
  Runs on this device. Nothing is sent elsewhere.
{/if}
{#if provider.disclosure}{provider.disclosure}{/if}

<style>
  strong {
    color: var(--mirno-ink);
    font-weight: 600;
  }
</style>
