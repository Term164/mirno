<script lang="ts">
  import { Wordmark } from "@mirno/views";
  import { tick, untrack } from "svelte";
  import { useApp, useUi } from "../../context";
  import { canBeAsked } from "../../lib/rules/provider";
  import { goesOn } from "../../lib/shortcuts";
  import { WELCOME_STEPS, type WelcomeStep } from "../../lib/state/welcome.svelte";
  import WelcomeAgent from "./WelcomeAgent.svelte";
  import WelcomeDatabase from "./WelcomeDatabase.svelte";
  import WelcomeHello from "./WelcomeHello.svelte";
  import WelcomeHorizon from "./WelcomeHorizon.svelte";
  import WelcomeQuestion from "./WelcomeQuestion.svelte";

  /** The first start, one thing at a time. It lies over the window, which waits underneath. */
  let { step }: { step: WelcomeStep } = $props();
  const app = useApp();
  const ui = useUi();
  const { welcome } = app;

  const agent = $derived(canBeAsked(app.providers.selected));
  const title = $derived.by((): string => {
    switch (step) {
      case "hello":
        return "Make production less scary.";
      case "agent":
        return "Your agent";
      case "database":
        return "Your first database";
      case "question":
        return agent ? "Ask your first question" : "Look around first";
    }
  });
  /** What the main button says. Null where the choices on the screen are the way on. */
  const onward = $derived.by((): string | null => {
    switch (step) {
      case "hello":
        return "Get started";
      case "agent":
        return agent ? "Continue" : "Continue without an agent";
      case "database":
        return app.connections.list.length > 0 ? "Continue" : null;
      case "question":
        return "Open Mirno";
    }
  });

  let heading: HTMLElement | null = null;

  /** Each screen is read from its title. Without a main button, Enter takes the first choice. */
  function focusOn(title: HTMLElement): void {
    heading = title;
    const choice = untrack(() => onward) ? null : title.parentElement?.querySelector("button");
    (choice ?? title).focus();
  }

  async function done(): Promise<void> {
    welcome.finish();
    // The window underneath takes the focus once it is no longer covered.
    await tick();
    ui.composerFocus.request();
  }

  function next(): void {
    if (step === "question") void done();
    else welcome.next();
  }

  function onKey(event: KeyboardEvent): void {
    if (onward && goesOn(event)) {
      event.preventDefault();
      next();
      return;
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    void done();
  }
</script>

<div
  class={["welcome", step]}
  role="dialog"
  aria-modal="true"
  aria-labelledby="welcome-title"
  tabindex="-1"
  onkeydown={onKey}
>
  <div class="scroll">
    {#key step}
      <div class="screen">
        {#if step === "hello"}
          <div class="column brand"><Wordmark size={28} /></div>
          <WelcomeHorizon />
        {/if}
        <div class="column">
          <h1 id="welcome-title" tabindex="-1" {@attach focusOn}>{title}</h1>
          {#if step === "hello"}<WelcomeHello />
          {:else if step === "agent"}<WelcomeAgent onReady={() => heading?.focus()} />
          {:else if step === "database"}<WelcomeDatabase />
          {:else}<WelcomeQuestion onDone={() => void done()} />{/if}
        </div>
      </div>
    {/key}
  </div>
  <footer>
    <span class="at">{welcome.number} of {WELCOME_STEPS.length}</span>
    {#if welcome.previous}
      <button type="button" class="m-btn quiet" onclick={() => welcome.back()}>Back</button>
    {/if}
    {#if step !== "question"}
      <button type="button" class="m-btn quiet" onclick={() => void done()}>Skip</button>
    {/if}
    {#if onward}
      <!-- Alone on this side, so a second press never lands on another button. -->
      <button type="button" class="m-btn primary onward" onclick={next}>{onward}</button>
    {/if}
  </footer>
</div>

<style>
  .welcome {
    position: fixed;
    inset: 0;
    z-index: var(--mirno-z-float);
    display: flex;
    flex-direction: column;
    background: var(--mirno-surface);
    outline: none;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: grid;
    align-items: center;
  }
  .screen {
    padding: var(--mirno-space-6) 0;
    animation: appear var(--mirno-duration-chart) var(--mirno-ease);
  }
  .column {
    box-sizing: border-box;
    max-width: 608px;
    margin: 0 auto;
    padding: 0 var(--mirno-space-5);
  }
  .brand {
    margin-bottom: var(--mirno-space-6);
  }
  h1 {
    margin: 0 0 var(--mirno-space-3);
    font-family: var(--mirno-font-display);
    font-size: 28px;
    font-weight: 700;
    line-height: 34px;
    letter-spacing: var(--mirno-tracking-section);
    outline: none;
  }
  .hello h1 {
    margin-top: var(--mirno-space-6);
    font-size: 40px;
    line-height: 44px;
  }
  /* Without weight, so that a screen can space its own text. */
  :where(.column) :global(p) {
    margin: 0;
    max-width: 68ch;
    font-size: var(--mirno-text-chat);
    line-height: var(--mirno-leading-chat);
  }
  .column :global(.aside) {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  footer {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-3) var(--mirno-space-5);
    border-top: 1px solid var(--mirno-rule);
  }
  .onward {
    margin-left: auto;
  }
  .at {
    margin-right: var(--mirno-space-2);
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  @keyframes appear {
    from {
      opacity: 0;
    }
  }
</style>
