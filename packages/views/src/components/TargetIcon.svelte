<script lang="ts">
  import Archive from "@lucide/svelte/icons/archive";
  import FlaskConical from "@lucide/svelte/icons/flask-conical";
  import Laptop from "@lucide/svelte/icons/laptop";
  import Lock from "@lucide/svelte/icons/lock";
  import ShieldQuestionMark from "@lucide/svelte/icons/shield-question-mark";
  import type { Environment } from "@mirno/contracts";

  let { environment, size = 16 }: { environment: Environment; size?: number } = $props();
</script>

<span class="icon" aria-hidden="true">
  {#if environment === "local"}
    <Laptop {size} />
  {:else if environment === "sandbox"}
    <FlaskConical {size} />
  {:else if environment === "productionDump"}
    <Archive {size} />
  {:else if environment === "production"}
    <Lock {size} />
  {:else}
    <ShieldQuestionMark {size} />
  {/if}
</span>

<style>
  .icon {
    display: inline-flex;
  }
</style>
