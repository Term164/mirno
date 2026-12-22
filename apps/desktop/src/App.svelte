<script lang="ts">
  import type { MirnoClient, Transport } from "@mirno/contracts";
  import { Wordmark } from "@mirno/views";
  import { onDestroy, onMount, untrack } from "svelte";
  import Shell from "./components/Shell.svelte";
  import StartupFailure from "./components/StartupFailure.svelte";
  import { provideApp } from "./context";
  import { AppState } from "./lib/state/app.svelte";
  import type { InitialView } from "./lib/state/initial";
  import { observesConnection } from "./lib/transport";
  import { watchWindowClose } from "./lib/window-close";

  interface Props {
    client: MirnoClient | null;
    transport: Transport | null;
    startupError: Error | null;
    initial?: InitialView;
  }

  let { client, transport, startupError, initial }: Props = $props();

  // The client never changes for the life of the window, so the state is made once.
  const app = untrack(() => (client ? new AppState(client) : null));
  if (app) provideApp(app);

  let stopObserving: (() => void) | undefined;
  let stopWatchingClose: (() => void) | undefined;
  let everConnected = false;

  async function begin(): Promise<void> {
    if (!app) return;
    await app.start();
    if (app.phase !== "ready" || !initial) return;
    if (initial.threadId) await app.threads.open(initial.threadId);
    if (initial.artifactId) await app.queries.focusArtifact(initial.artifactId, null);
    if (initial.proposalId) await app.proposals.open(initial.proposalId);
  }

  onMount(() => {
    if (!app) return;
    stopWatchingClose = watchWindowClose({ beforeClose: () => app.queries.beforeClose() });
    if (transport && observesConnection(transport)) {
      stopObserving = transport.onState((state) => {
        const previous = app.link;
        app.link = state;
        if (state === "connected" && everConnected && previous === "disconnected")
          void app.refetchAfterReconnect();
        if (state === "connected") everConnected = true;
      });
    }
    void begin();
  });

  onDestroy(() => {
    stopObserving?.();
    stopWatchingClose?.();
    app?.dispose();
  });
</script>

<div class="mirno-view root">
  {#if !app}
    <StartupFailure
      error={{
        code: "APP_NOT_RUNNING",
        message: startupError?.message ?? "The app could not start.",
      }}
      onRetry={() => location.reload()}
    />
  {:else if app.phase === "starting"}
    <div class="starting" role="status">
      <Wordmark size={28} />
      <p>Opening your projects.</p>
    </div>
  {:else if app.phase === "failed" && app.failure}
    <StartupFailure error={app.failure} onRetry={() => void begin()} />
  {:else}
    <Shell />
  {/if}
</div>

<style>
  .root {
    height: 100%;
    background: var(--mirno-canvas);
  }
  .starting {
    height: 100%;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 12px;
    color: var(--mirno-muted);
  }
</style>
