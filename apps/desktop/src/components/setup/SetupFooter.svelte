<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import type { Snippet } from "svelte";
  import { useSetup } from "../../lib/setup/context";

  interface Props {
    /** Closes now and drops what was typed. Only offered after the question. */
    onDiscard: () => void;
    /** The buttons that go on, while there is no question to answer. */
    children: Snippet;
  }

  let { onDiscard, children }: Props = $props();

  const setup = useSetup();
  const waiting = $derived(
    setup.wait === "removal"
      ? "Waiting for you to confirm the removal in the Mirno dialog. Nothing is removed until you do."
      : setup.wait === "lowering"
        ? "Waiting for you to confirm the lower protection in the Mirno dialog. Nothing is saved until you do."
        : setup.wait === "reading"
          ? "Waiting for you to confirm in the Mirno dialog that agents may read without asking. Nothing is saved until you do."
          : setup.wait === "accounts"
            ? "Waiting for you to confirm in the Mirno dialog that Mirno may create accounts on this server. Nothing is saved until you do."
            : null,
  );
  const reload = $derived(setup.reloadOffered);
  const failedTitle = $derived.by(() => {
    if (setup.failed?.step === "removal") return "The connection was not removed";
    if (setup.failed?.step === "opening") return "The database was not opened";
    if (reload) return "The connection changed";
    return setup.failed?.error.code === "NAME_TAKEN" ? "The name is taken" : "It was not saved";
  });

  let alertBox = $state<HTMLElement | undefined>();
  let keepButton = $state<HTMLButtonElement | undefined>();
  $effect(() => setup.focusAlert.consume(() => alertBox?.focus()));
  $effect(() => {
    if (setup.closeAsk) keepButton?.focus();
  });
</script>

<footer class="foot">
  {#if setup.failed}
    <div class="alert" tabindex="-1" bind:this={alertBox}>
      <StateNotice
        tone="production"
        compact
        title={failedTitle}
        body={setup.failed.error.message}
        live="alert"
        actions={reload
          ? [{ label: "Discard my input and reload", onclick: () => void setup.reload() }]
          : []}
      >
        <p class="kept">Everything you typed is still here.</p>
      </StateNotice>
    </div>
  {/if}

  {#if waiting}
    <p class="waiting" role="status">{waiting}</p>
  {/if}

  {#if setup.closeAsk}
    <div class="ask" role="alertdialog" aria-labelledby="close-title" aria-describedby="close-body">
      <p id="close-title" class="ask-title">Close without saving?</p>
      <p id="close-body">What you typed here is dropped, including any password.</p>
      <div class="buttons">
        <button
          type="button"
          class="m-btn primary"
          bind:this={keepButton}
          onclick={() => setup.keepEditing()}
        >
          Keep editing
        </button>
        <button type="button" class="m-btn danger" onclick={onDiscard}>
          Close and drop my input
        </button>
      </div>
    </div>
  {:else}
    {@render children()}
  {/if}
</footer>

<style>
  .foot {
    display: grid;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-3) var(--mirno-space-4);
    border-top: 1px solid var(--mirno-rule);
    background: var(--mirno-surface);
    max-height: 60%;
    overflow: auto;
  }
  .alert {
    outline-offset: 2px;
  }
  .kept {
    color: var(--mirno-muted);
  }
  .waiting {
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border-left: 3px solid var(--mirno-info);
    background: var(--mirno-info-wash);
    border-radius: var(--mirno-radius-control);
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2);
  }
  .ask {
    display: grid;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-left: 3px solid var(--mirno-review);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-review-wash);
  }
  .ask-title {
    font-weight: 600;
  }
</style>
