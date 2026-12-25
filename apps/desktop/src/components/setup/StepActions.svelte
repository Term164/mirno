<script lang="ts">
  import { useSetup } from "../../lib/setup/context";

  /** Cancel: asks first when there is unsaved input. */
  let { onClose }: { onClose: () => void } = $props();

  const setup = useSetup();
  const { wizard } = setup;
  const last = $derived(wizard.step === "agents");
  const blocker = $derived(last ? setup.saveBlocker : setup.checkBlocker);
  /** What the window is busy with is on the button already. */
  const reason = $derived(setup.busy ? null : blocker);
  const label = $derived.by(() => {
    if (setup.checkSession.checking) return "Connecting";
    if (setup.saving) return "Adding";
    return last ? "Add connection" : "Continue";
  });
</script>

<div class="buttons">
  {#if wizard.step === "connect"}
    <button type="button" class="m-btn" onclick={onClose}>Cancel</button>
  {:else}
    <button type="button" class="m-btn" disabled={setup.busy} onclick={() => wizard.back()}>
      Back
    </button>
  {/if}
  <span class="grow"></span>
  {#if wizard.skipOffered}
    <button type="button" class="m-btn" disabled={setup.busy} onclick={() => wizard.skip()}>
      Continue without connecting
    </button>
  {/if}
  <button
    type="button"
    class="m-btn primary"
    aria-disabled={blocker ? "true" : undefined}
    aria-describedby={reason ? "step-blocker" : undefined}
    onclick={() => void wizard.next()}
  >
    {label}
  </button>
</div>
{#if reason}
  <p id="step-blocker" class="reason">{reason}</p>
{/if}

<style>
  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2);
  }
  .grow {
    flex: 1;
  }
  .reason {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    text-align: right;
  }
</style>
