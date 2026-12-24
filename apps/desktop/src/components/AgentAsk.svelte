<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import { onMount } from "svelte";
  import { useApp, useUi } from "../context";
  import { NEXT_ACTION_LABELS } from "../lib/next-actions";
  import { providerStatusText } from "../lib/rules/provider";
  import type { Ask, TabQuestion } from "../lib/state/ask.svelte";
  import type { Idea } from "../lib/suggest";
  import ProviderDisclosure from "./ProviderDisclosure.svelte";

  /** Asks the agent about what is on screen, with a button or in the person's own words. */
  interface Props {
    ask: Ask;
    /** What this is for. It is read out, and shown unless `quiet`. */
    title: string;
    quiet?: boolean;
    /** Whether the field has the focus when it appears. */
    focus?: boolean;
    /** The one thing most people want here. */
    main?: Idea | null;
    ideas?: readonly Idea[];
    field: { label: string; placeholder: string };
    /** Says what goes to the agent beside the words. */
    goesAlong?: string | null;
    /** Makes the question. `own` is true for the person's own words. Null sends nothing. */
    question: (text: string, own: boolean) => TabQuestion | null | Promise<TabQuestion | null>;
  }

  let {
    ask,
    title,
    quiet = false,
    focus = false,
    main = null,
    ideas = [],
    field,
    goesAlong = null,
    question,
  }: Props = $props();
  const app = useApp();
  const ui = useUi();
  const id = $props.id();

  let words = $state("");

  let input = $state<HTMLInputElement>();
  onMount(() => {
    if (focus) input?.focus();
  });

  const provider = $derived(app.providers.selected);

  /** Why nothing can be asked now. */
  const wait = $derived.by(() => {
    if (provider && provider.status.kind !== "ready")
      return `${provider.name}: ${providerStatusText(provider.status)}.`;
    if (app.threads.conversations.active?.running)
      return "The agent is still answering. Stop it or wait for it to finish.";
    return null;
  });
  const blocked = $derived(wait !== null || app.threads.composer.sending);

  async function send(text: string, own: boolean): Promise<void> {
    if (blocked) return;
    const made = await question(text, own);
    if (made) await app.threads.composer.askAbout(ask, made);
  }

  async function sendWords(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    const text = words.trim();
    if (text === "" || blocked) return;
    words = "";
    await send(text, true);
    // Words that were not sent come back.
    if (ask.error && words === "") words = text;
  }
</script>

<section class="ask" aria-labelledby="{id}-title">
  <h2 id="{id}-title" class={quiet ? "mirno-sr-only" : undefined}>{title}</h2>
  {#if main || ideas.length > 0}
    <div class="ideas">
      {#if main}
        <button
          type="button"
          class={["m-btn", ask.asked === null && "primary"]}
          disabled={blocked}
          onclick={() => void send(main.question, false)}
        >
          {main.label}
        </button>
      {/if}
      {#each ideas as idea (idea.label)}
        <button
          type="button"
          class="m-btn"
          disabled={blocked}
          onclick={() => void send(idea.question, false)}
        >
          {idea.label}
        </button>
      {/each}
    </div>
  {/if}
  <form onsubmit={(event) => void sendWords(event)}>
    <input
      class="m-input"
      aria-label={field.label}
      placeholder={field.placeholder}
      bind:value={words}
      bind:this={input}
    />
    <button type="submit" class="m-btn" disabled={blocked || words.trim() === ""}>Ask</button>
  </form>
  {#if ask.error}
    <StateNotice
      tone="production"
      compact
      title={ask.error.message}
      live="alert"
      actions={ask.error.nextAction === "openProviderSetup"
        ? [
            {
              label: NEXT_ACTION_LABELS.openProviderSetup ?? "Open provider setup",
              onclick: () => ui.openSettings("providers"),
            },
          ]
        : []}
    />
  {/if}
  {#if provider}
    <p class="who">
      {#if wait}{wait}{:else}{provider.name} answers. {goesAlong ?? ""}
        <ProviderDisclosure {provider} />{/if}
    </p>
  {/if}
</section>

<style>
  .ask {
    display: grid;
    gap: 12px;
    padding: 8px 0;
  }
  h2 {
    margin: 0;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 600;
  }
  .ideas {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .ideas .m-btn {
    max-width: 100%;
    overflow-wrap: anywhere;
  }
  form {
    display: flex;
    gap: 8px;
    max-width: 68ch;
  }
  .m-input {
    flex: 1;
    min-width: 0;
  }
  .who {
    margin: 0;
    max-width: 68ch;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
