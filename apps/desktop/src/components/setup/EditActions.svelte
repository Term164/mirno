<script lang="ts">
  import { useSetup } from "../../lib/setup/context";

  /** Cancel or Close: asks first when there is unsaved input. */
  let { onClose }: { onClose: () => void } = $props();

  const setup = useSetup();
  const blocker = $derived(setup.saveBlocker);
  const note = $derived(setup.checkNote);
  const checkBlocker = $derived(setup.checkBlocker);
</script>

<div class="buttons">
  <button
    type="button"
    class="m-btn danger remove"
    disabled={setup.busy}
    onclick={() => void setup.remove()}
  >
    Remove connection…
  </button>
  <span class="grow"></span>
  {#if !note.checked}
    <!-- The same check as in the Check section, within reach of the sentence that asks for it. -->
    <button
      type="button"
      class="m-btn"
      aria-disabled={checkBlocker || setup.checkSession.checking ? "true" : undefined}
      title={checkBlocker ?? undefined}
      onclick={() => void setup.check()}
    >
      {setup.checkSession.checking ? "Testing" : "Test these settings"}
    </button>
  {/if}
  <button type="button" class="m-btn" disabled={setup.saving || setup.removing} onclick={onClose}>
    {setup.saved || setup.added ? "Close" : "Cancel"}
  </button>
  <button
    type="button"
    class="m-btn primary"
    aria-disabled={blocker ? "true" : undefined}
    aria-describedby={blocker ? "save-blocker check-note" : "check-note"}
    onclick={() => void setup.save()}
  >
    {setup.saving ? "Saving" : "Save changes"}
  </button>
</div>
{#if blocker}
  <p id="save-blocker" class="reason">{blocker}</p>
{/if}
<p id="check-note" class="reason" data-checked={note.checked}>{note.text}</p>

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
