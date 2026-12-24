<script lang="ts">
  import type { Provider } from "@mirno/contracts";
  import { Check, Copy } from "@lucide/svelte";
  import { CopyFeedback } from "../lib/clipboard.svelte";
  import { nextStep } from "../lib/rules/provider";

  /** The one thing a person has to do next before an agent can be asked. */
  let { provider }: { provider: Provider } = $props();

  const step = $derived(nextStep(provider));
  const feedback = new CopyFeedback<string>();
</script>

{#if step}
  <div class="step">
    <p>{step.text}</p>
    {#if step.command}
      {const command = $derived(step.command)}
      <div class="command">
        <code>{command}</code>
        <button
          type="button"
          class="m-btn"
          aria-label="Copy the command for {provider.name}"
          onclick={() => void feedback.copy(command, command, "Copied.")}
        >
          {#if feedback.copied === command}<Check size={16} aria-hidden="true" />Copied
          {:else}<Copy size={16} aria-hidden="true" />Copy{/if}
        </button>
      </div>
      {#if feedback.refused}
        <p role="alert">Mirno could not use the clipboard. Select the text above and copy it.</p>
      {/if}
    {/if}
    {#if step.account}<p class="account">{step.account}</p>{/if}
  </div>
{/if}

<style>
  .step {
    display: grid;
    gap: 4px;
  }
  p {
    margin: 0;
  }
  .account {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .command {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 4px 4px 12px;
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-header-fill);
  }
  code {
    flex: 1;
    min-width: 0;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    overflow-wrap: anywhere;
    user-select: text;
  }
  .command .m-btn {
    flex: none;
  }
</style>
