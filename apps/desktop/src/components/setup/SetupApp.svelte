<script lang="ts">
  import { defaults, type Connection } from "@mirno/contracts";
  import { Mark, StateNotice, counted } from "@mirno/views";
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { announcer } from "../../lib/announce.svelte";
  import type { SetupClient } from "../../lib/setup/client";
  import { provideSetup } from "../../lib/setup/context";
  import { SetupState, type SetupTarget } from "../../lib/setup/state.svelte";
  import { addedText, createdAccountsText, openLabel, sameServerText } from "../../lib/setup/text";
  import { SETUP_STEPS, type SetupStep } from "../../lib/setup/wizard.svelte";
  import { asksToClose, goesOn } from "../../lib/shortcuts";
  import { closeThisWindowOrSay, watchWindowClose } from "../../lib/window-close";
  import AgentsStep from "./AgentsStep.svelte";
  import ConnectStep from "./ConnectStep.svelte";
  import EditActions from "./EditActions.svelte";
  import EditForm from "./EditForm.svelte";
  import PurposeStep from "./PurposeStep.svelte";
  import SetupFooter from "./SetupFooter.svelte";
  import StepActions from "./StepActions.svelte";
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

  /** Whether the page asks the questions about a new connection. */
  const guided = $derived(setup?.phase === "ready" && setup.guided);
  const title = $derived(
    setup?.editing && !setup.finished ? "Edit connection" : "Add a connection",
  );
  const STEPS: Record<SetupStep, typeof ConnectStep> = {
    connect: ConnectStep,
    purpose: PurposeStep,
    agents: AgentsStep,
  };

  $effect(() => {
    document.title = `${title} · ${defaults.product.name}`;
  });

  $effect(() =>
    setup?.fields.focusFirst.consume(() => {
      void tick().then(() => {
        const first = body?.querySelector<HTMLElement>("[aria-invalid='true']");
        first?.scrollIntoView({ block: "center" });
        // A group of choices takes no focus itself. The choice that was made does.
        (first?.querySelector<HTMLElement>("input:checked") ?? first)?.focus();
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
      if (guided) focusStep();
      else if (target.otherDatabases) void setup.listOthers();
      else void tick().then(() => document.getElementById("setup-name")?.focus());
    }
  });

  /** A step starts at its question, on the answer that is chosen or the first one. */
  function focusStep(): void {
    void tick().then(() => {
      body?.scrollTo({ top: 0 });
      const first =
        body?.querySelector<HTMLElement>("input:checked") ??
        body?.querySelector<HTMLElement>("input");
      first?.focus();
    });
  }
  $effect(() => setup?.wizard.focusStep.consume(focusStep));

  /**
   * Ends the window. Only the host can do that, so this asks it to. What was typed is dropped
   * when the window goes, not before: if the host does not close it, the person still has it.
   */
  function closeWindow(): void {
    closeThisWindowOrSay(() => {
      if (setup) setup.closeHint = true;
    });
  }

  /** Cancel and Close ask first when there is input nobody saved. */
  function onClose(): void {
    if (!setup) return;
    if (setup.requestClose()) closeWindow();
  }

  /** Goes on in the main window with what was added. This window has done its work then. */
  async function openAdded(connection: Connection): Promise<void> {
    if (await setup?.open(connection)) onClose();
  }

  /** What can be done once everything is added. Enter does the first of them. */
  const last = $derived.by(() => {
    const connection = setup?.toOpen;
    const close = { label: "Close", onclick: closeWindow };
    if (!connection) return [close];
    return [{ label: openLabel(connection), onclick: () => void openAdded(connection) }, close];
  });

  /** Enter presses the main button of a step, and the first one once the connection is added. */
  function onEnter(event: KeyboardEvent): void {
    if (!setup || setup.phase !== "ready" || setup.closeAsk) return;
    if (setup.finished) {
      event.preventDefault();
      last[0]?.onclick();
    } else if (setup.guided) {
      event.preventDefault();
      void setup.wizard.next();
    }
  }

  function onKeyDown(event: KeyboardEvent): void {
    if (goesOn(event)) {
      onEnter(event);
      return;
    }
    if (!asksToClose(event) || event.defaultPrevented || !setup) return;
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
    setTimeout(() => setup?.fields.released());
  }

  onMount(() => {
    if (setup) void setup.load();
    // The host asks before it closes this window: the title bar, the keyboard and Quit all come
    // here. With unsaved input the page answers "stay" and asks the person itself.
    return watchWindowClose({
      beforeClose: async () => setup?.requestClose() ?? true,
      unsaved: () => setup?.unsaved ?? false,
    });
  });

  onDestroy(() => setup?.dispose());
</script>

<svelte:window
  onkeydown={onKeyDown}
  onpagehide={() => setup?.dispose()}
  onpointerdown={() => setup?.fields.pressed()}
  onpointerup={onReleased}
  onpointercancel={onReleased}
/>

{#snippet notOpened()}
  {#if setup?.failed?.step === "opening"}
    <p class="hint">It was not opened. {setup.failed.error.message}</p>
  {/if}
{/snippet}

<div class="mirno-view setup" style:--form-max="{defaults.setupWindow.formMaxPx}px">
  <header class="top" style:height="{defaults.layout.topBarPx}px">
    <Mark size={20} />
    {#if guided && setup}
      <p class="title">{title}</p>
      <p class="count">Step {setup.wizard.number} of {SETUP_STEPS.length}</p>
    {:else}
      <h1>{title}</h1>
    {/if}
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
  {:else if setup.finished && setup.added}
    <main class="center">
      <StateNotice
        tone={setup.added.failed ? "review" : "success"}
        title="Added {counted(setup.added.connections.length, 'database', 'databases')}"
        body={addedText(setup.added)}
        live="status"
        actions={last}
      />
      {@render notOpened()}
      {#if setup.closeHint}
        <p class="hint">Close this window with its own close button.</p>
      {/if}
    </main>
  {:else if setup.finished && setup.saved}
    <main class="center">
      <StateNotice
        tone="success"
        title="Added {setup.saved.connection.name}"
        body="It is in {setup.project?.name ??
          'the project'} now. You can change your answers with Edit connection."
        live="status"
        actions={last}
      >
        {#if setup.saved.accounts}
          <p class="hint accounts">{createdAccountsText(setup.saved.accounts)}</p>
        {/if}
      </StateNotice>
      {@render notOpened()}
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
            body="Your input is still here. Testing and saving wait until the link is back."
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
            title="Saved {setup.saved.connection.name}"
            live="status"
          >
            <p class="hint">
              {#if setup.saved.revisionChanged}
                The connection moved to a new revision. Its earlier access grants ended, its
                sessions closed and its running queries stopped.
              {:else if setup.saved.renamed}
                Only the name changed. Nothing was interrupted.
              {:else}
                The settings are the same as before. Nothing was interrupted.
              {/if}
            </p>
            {#if setup.saved.accounts}
              <p class="hint accounts">{createdAccountsText(setup.saved.accounts)}</p>
            {/if}
            {#if setup.saved.sameServer}
              <p class="hint accounts">{sameServerText(setup.saved.sameServer)}</p>
            {/if}
            {#if setup.saved.identity === "willBeLearned" && !setup.saved.created}
              <p class="hint">
                Mirno will remember the database it finds at this address and tell you if another
                one answers later.
              </p>
            {/if}
            {#if setup.closeHint}
              <p class="hint">Close this window with its own close button.</p>
            {/if}
          </StateNotice>
        {/if}

        <div class="sections">
          {#if setup.guided}
            {const Step = $derived(STEPS[setup.wizard.step])}
            <Step />
          {:else}
            <EditForm onOpen={(connection) => void openAdded(connection)} />
          {/if}
        </div>
      </main>
    </div>
    <SetupFooter onDiscard={closeWindow}>
      {#if setup.guided}<StepActions {onClose} />{:else}<EditActions {onClose} />{/if}
    </SetupFooter>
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
  h1,
  .title {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
  }
  .count {
    margin-left: auto;
    color: var(--mirno-muted);
  }
  .accounts {
    overflow-wrap: anywhere;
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
  .body :global(h1) {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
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
