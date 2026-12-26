<script lang="ts">
  import AgentSetup from "../AgentSetup.svelte";

  let { onReady }: { onReady: () => void } = $props();
</script>

<p>
  Mirno works with the agent you already have, on your own account. It reads only what you allow,
  and it cannot approve a change.
</p>
<div class="agents"><AgentSetup level={2} {onReady} /></div>

<style>
  .agents {
    margin-top: var(--mirno-space-5);
  }
</style>
