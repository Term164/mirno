<script lang="ts">
  import type { ServiceError } from "@mirno/contracts";
  import { StateNotice, Wordmark } from "@mirno/views";

  interface Props {
    error: ServiceError;
    onRetry: () => void;
  }

  let { error, onRetry }: Props = $props();

  const title = $derived(
    error.code === "APP_NOT_RUNNING" ? "Mirno could not start its service" : "Mirno could not open",
  );
</script>

<main class="failure">
  <Wordmark size={28} />
  <div class="card">
    <StateNotice
      tone="production"
      {title}
      body={error.message}
      live="alert"
      actions={[{ label: "Try again", onclick: onRetry }]}
    >
      <p class="hint">
        Your databases were not touched. Nothing has run. You can close this window and open Mirno
        again.
      </p>
    </StateNotice>
  </div>
</main>

<style>
  .failure {
    height: 100%;
    display: grid;
    place-content: center;
    justify-items: start;
    gap: 24px;
    padding: 32px;
  }
  .card {
    width: min(560px, 100%);
  }
  .hint {
    margin-top: 8px;
    color: var(--mirno-muted);
  }
</style>
