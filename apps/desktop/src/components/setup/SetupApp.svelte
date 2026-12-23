<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { Mark, StateNotice } from "@mirno/views";
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { announcer } from "../../lib/announce.svelte";
  import type { SetupClient } from "../../lib/setup/client";
  import { provideSetup } from "../../lib/setup/context";
  import { takesChangeAccount } from "../../lib/setup/form";
  import { SetupState, type SetupTarget } from "../../lib/setup/state.svelte";
  import { closeThisWindow, watchWindowClose } from "../../lib/window-close";
  import ChangeAccountSection from "./ChangeAccountSection.svelte";
  import CheckSection from "./CheckSection.svelte";
  import ConnectionSection from "./ConnectionSection.svelte";
  import DatabaseSection from "./DatabaseSection.svelte";
  import PasswordSection from "./PasswordSection.svelte";
  import RestrictedSection from "./RestrictedSection.svelte";
  import SetupFooter from "./SetupFooter.svelte";
  import SshSection from "./SshSection.svelte";
  import TlsSection from "./TlsSection.svelte";
  import "./setup.css";

  interface Props {
    client: SetupClient | null;
    startupError: Error | null;
    target: SetupTarget;
  }

  let { client, startupError, target }: Props = $props();

  // The client never changes for the life of the window, so the state is made once.
  const setup = untrack(() => (client ? new SetupState(client, target) : null));
  if (setup) provideSetup(setup);

  let body = $state<HTMLElement | undefined>();

  const title = $derived(setup?.editing ? "Edit connection" : "Add a connection");

  $effect(() => {
    document.title = `${title} · ${defaults.product.name}`;
  });

  $effect(() =>
    setup?.focusProblem.consume(() => {
      void tick().then(() => {
        const first = body?.querySelector<HTMLElement>("[aria-invalid='true']");
        first?.scrollIntoView({ block: "center" });
        first?.focus();
      });
    }),
  );

  // The news of a save is at the top of the form, and Save is mostly pressed further down.
  $effect(() => {
    if (setup?.saved) void tick().then(() => body?.scrollTo({ top: 0 }));
  });

  let loaded = false;
  $effect(() => {
    if (setup?.phase === "ready" && !loaded) {
      loaded = true;
      void tick().then(() => document.getElementById("setup-name")?.focus());
    }
  });

  /**
   * Ends the window. Only the host can do that, so this asks it to. What was typed is dropped
   * when the window goes, not before: if the host does not close it, the person still has it.
   */
  function closeWindow(): void {
    void closeThisWindow().catch(() => undefined);
    // A window the host or the browser did not close stays. Say so instead of doing nothing.
    setTimeout(() => {
      if (setup && document.visibilityState !== "hidden") setup.closeHint = true;
    }, defaults.setupWindow.closeHintDelayMs);
  }

  /** Cancel and Close ask first when there is input nobody saved. */
  function onClose(): void {
    if (!setup) return;
    if (setup.requestClose()) closeWindow();
  }

  function onKeyDown(event: KeyboardEvent): void {
    if (event.key !== "Escape" || event.defaultPrevented || !setup) return;
    if (setup.phase !== "ready" || setup.busy) return;
    if (setup.closeAsk) {
      setup.keepEditing();
      return;
    }
    event.preventDefault();
    onClose();
  }

  /** The click comes after the release, and is decided by where things are at that moment. */
  function onReleased(): void {
    setTimeout(() => setup?.released());
  }

  onMount(() => {
    if (setup) void setup.load();
    // The host asks before it closes this window: the title bar, the keyboard and Quit all come
    // here. With unsaved input the page answers "stay" and asks the person itself.
    return watchWindowClose({
      beforeClose: async () => setup?.requestClose() ?? true,
      unsaved: () => Boolean(setup?.dirty && !setup.removed),
    });
  });

  onDestroy(() => setup?.dispose());
</script>

<svelte:window
  onkeydown={onKeyDown}
  onpagehide={() => setup?.dispose()}
  onpointerdown={() => setup?.pressed()}
  onpointerup={onReleased}
  onpointercancel={onReleased}
/>

<div class="mirno-view setup" style:--form-max="{defaults.setupWindow.formMaxPx}px">
  <header class="top" style:height="{defaults.layout.topBarPx}px">
    <Mark size={20} />
    <h1>{title}</h1>
  </header>

  {#if !setup}
    <main class="center">
      <StateNotice
        tone="production"
        title="Mirno's service is not reachable"
        body={startupError?.message ?? "The setup window could not start."}
        live="alert"
        actions={[{ label: "Try again", onclick: () => location.reload() }]}
      >
        <p class="hint">Nothing was saved. Close this window and open it again from Mirno.</p>
      </StateNotice>
    </main>
  {:else if setup.phase === "loading"}
    <main class="center"><p role="status" class="hint">Loading the connection.</p></main>
  {:else if setup.phase === "failed" && setup.failure}
    <main class="center">
      <StateNotice
        tone="production"
        title={setup.serviceGone
          ? "Mirno's service is not reachable"
          : "The connection could not be opened"}
        body={setup.failure.message}
        live="alert"
        actions={[
          { label: "Try again", onclick: () => void setup.load() },
          { label: "Close", onclick: closeWindow },
        ]}
      />
    </main>
  {:else if setup.removed}
    <main class="center">
      <StateNotice
        tone="success"
        title="{setup.removed.name} was removed"
        body="Threads, results and changes that used it stay readable. Nothing can run on it any more."
        live="status"
        actions={[{ label: "Close", onclick: closeWindow }]}
      />
      {#if setup.closeHint}
        <p class="hint">Close this window with its own close button.</p>
      {/if}
    </main>
  {:else}
    <div class="scroll" bind:this={body}>
      <main class="body">
        {#if setup.link === "disconnected"}
          <StateNotice
            tone="production"
            compact
            title="No connection to Mirno's service"
            body="Your input is still here. Checking and saving wait until the link is back."
            live="alert"
          />
        {:else if setup.serviceGone}
          <StateNotice
            tone="production"
            compact
            title="The last request did not reach Mirno's service"
            body="Your input is still here. Try again."
            live="alert"
          />
        {/if}

        {#if setup.saved}
          <StateNotice
            tone="success"
            compact
            title={setup.saved.created
              ? `Added ${setup.saved.connection.name}`
              : `Saved ${setup.saved.connection.name}`}
            live="status"
          >
            <p class="hint">
              {#if setup.saved.created}
                It is in {setup.project?.name ?? "the project"} now. No password or passphrase stays in
                this window.
              {:else if setup.saved.revisionChanged}
                The connection moved to a new revision. Its earlier access grants ended, its
                sessions closed and its running queries stopped.
              {:else}
                Only the name changed. Nothing was interrupted.
              {/if}
            </p>
            {#if setup.saved.identity === "willBeLearned" && !setup.saved.created}
              <p class="hint">
                Mirno will remember the database it finds at the new address and tell you if another
                one answers later.
              </p>
            {/if}
            {#if setup.closeHint}
              <p class="hint">Close this window with its own close button.</p>
            {/if}
          </StateNotice>
        {/if}

        <div class="sections">
          <ConnectionSection />
          <DatabaseSection />
          {#if setup.values.engine !== "sqlite"}
            <PasswordSection />
            {#if takesChangeAccount(setup.values)}
              <ChangeAccountSection />
            {/if}
            <TlsSection />
            <SshSection />
          {/if}
          <RestrictedSection />
          <CheckSection />
        </div>
      </main>
    </div>
    <SetupFooter {onClose} onDiscard={closeWindow} />
  {/if}

  <div class="mirno-sr-only" role="status" aria-live="polite">{announcer.polite}</div>
  <div class="mirno-sr-only" role="alert" aria-live="assertive">{announcer.assertive}</div>
</div>

<style>
  .setup {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--mirno-surface);
  }
  .top {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    flex: none;
    padding: 0 var(--mirno-space-4);
    border-bottom: 1px solid var(--mirno-rule);
    background: var(--mirno-canvas);
  }
  h1 {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .body {
    display: grid;
    gap: var(--mirno-space-4);
    max-width: var(--form-max);
    margin: 0 auto;
    padding: var(--mirno-space-4);
  }
  .sections {
    display: grid;
    gap: var(--mirno-space-4);
  }
  .sections > :global(section) {
    display: grid;
    gap: var(--mirno-space-3);
    padding-top: var(--mirno-space-4);
    border-top: 1px solid var(--mirno-rule);
  }
  .sections > :global(section:first-child) {
    padding-top: 0;
    border-top: 0;
  }
  .body :global(h2) {
    font-size: var(--mirno-text-chat);
    line-height: var(--mirno-leading-chat);
    font-weight: 700;
  }
  .center {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: grid;
    align-content: start;
    gap: var(--mirno-space-3);
    max-width: var(--form-max);
    width: 100%;
    margin: 0 auto;
    padding: var(--mirno-space-5) var(--mirno-space-4);
    box-sizing: border-box;
  }
  .hint {
    color: var(--mirno-muted);
  }
</style>
