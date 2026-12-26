<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { Maximize2, PanelRightClose, X } from "@lucide/svelte";
  import { StateNotice } from "@mirno/views";
  import { tick } from "svelte";
  import { useApp, useUi } from "../context";
  import { providerObstacle } from "../lib/rules/provider";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { suggestQuestions } from "../lib/suggest";
  import Composer from "./Composer.svelte";
  import IconButton from "./IconButton.svelte";
  import MessageView from "./MessageView.svelte";
  import PaneLead from "./PaneLead.svelte";

  interface Props {
    /** It has the window, stands beside the tabs, or lies over them where there is no room. */
    place: "window" | "docked" | "overlay";
    railDocked?: boolean;
    railOpen?: boolean;
    onToggle: () => void;
  }

  let { place, railDocked = true, railOpen = false, onToggle }: Props = $props();
  const app = useApp();
  const ui = useUi();
  const commands = useCommands();

  let scroller: HTMLDivElement | undefined;
  let pinned = true;
  /** Help with a first question comes once the person turns to the field, and then it stays. */
  let asking = $state(false);

  const provider = $derived(app.providers.selected);
  const conversation = $derived(app.threads.conversations.active);
  const messages = $derived(conversation?.messages ?? []);
  const connection = $derived(app.promptConnection);
  const reads = $derived(connection?.agentReads);
  const catalog = $derived(app.connections.catalogOf(connection?.id));
  const suggestions = $derived(
    reads === "never" ? [] : suggestQuestions(provider, catalog, connection),
  );
  const wide = $derived(place === "window");
  const title = $derived(app.threads.list.active?.title ?? "New conversation");
  const openTabs = $derived(app.tabs.tabs.length);
  const hasNew = $derived(app.tabs.tabs.some((tab) => tab.unseen));
  const obstacle = $derived(provider ? providerObstacle(provider.status) : null);

  function onScroll(): void {
    if (!scroller) return;
    pinned =
      scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight <
      defaults.agentPane.stickToBottomPx;
  }

  $effect(() => {
    void conversation?.messages;
    // The pane can be gone by then, when a tab opened in its place.
    if (pinned) void tick().then(() => scroller?.scrollTo({ top: scroller.scrollHeight }));
  });

  $effect(() => {
    if (conversation?.unseen) conversation.unseen = false;
  });

  function suggest(text: string): void {
    app.threads.composer.text = text;
    ui.composerFocus.request();
  }
</script>

{#snippet questions()}
  {#if suggestions.length > 0}
    <ul class="questions" aria-label="Questions to start with">
      {#each suggestions as suggestion (suggestion)}
        <li>
          <button type="button" class="m-btn start" onclick={() => suggest(suggestion)}>
            {suggestion}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
{/snippet}

<div
  class={["agent", wide && "wide", messages.length === 0 && "blank"]}
  style:--column="{defaults.layout.conversationMaxPx}px"
>
  <div class="head">
    {#if wide && !railDocked}<PaneLead {railOpen} />{/if}
    <svelte:element this={wide ? "h1" : "h2"} class="title" {title}>{title}</svelte:element>
    {#if wide}
      {#if openTabs > 0}
        <button type="button" class="m-btn" onclick={() => app.tabs.show()}>
          Tabs · {openTabs}
          {#if hasNew}<span class="new">new</span>{/if}
        </button>
      {/if}
    {:else}
      {#if openTabs > 0}
        <IconButton
          icon={Maximize2}
          label={commands.get("hideTabs").label}
          onclick={() => void commands.get("hideTabs").run()}
        />
      {/if}
      <IconButton
        icon={place === "docked" ? PanelRightClose : X}
        label={place === "docked" ? "Collapse agent pane" : "Close agent pane"}
        shortcut={commands.get("toggleAgent").shortcutLabel ?? undefined}
        onclick={onToggle}
      />
    {/if}
  </div>

  <div
    class="messages"
    bind:this={scroller}
    onscroll={onScroll}
    role="log"
    aria-label="Conversation"
    aria-live="off"
  >
    {#if provider && obstacle}
      <StateNotice
        tone="review"
        title="{provider.name} is not ready"
        body={obstacle}
        actions={[{ label: "Open provider setup", onclick: () => ui.openSettings("providers") }]}
      />
    {:else if app.providers.list.length === 0}
      <StateNotice
        tone="neutral"
        title="No provider yet"
        body="Mirno uses the agent you already have. Set one up in Settings."
        actions={[{ label: "Open provider setup", onclick: () => ui.openSettings("providers") }]}
      />
    {/if}

    {#if app.loadError}
      <StateNotice
        tone="production"
        title="The thread did not load"
        body={app.loadError.message}
        live="alert"
      />
    {/if}

    {#each messages as message (message.id)}
      <MessageView {message} />
    {/each}

    {#if messages.length === 0}
      <div class="starter">
        <h2>Ask about your data</h2>
        {#if (asking || wide) && reads !== "never"}
          <p>
            The agent can read what you allow, run read-only queries and draw charts.
            {#if reads === "withoutAsking"}
              It reads without asking here, as you decided for this connection. It cannot change
              data.
            {:else}
              It asks before it reads, and it cannot change data.
            {/if}
          </p>
        {/if}
        {#if asking && !wide}{@render questions()}{/if}
      </div>
    {/if}
  </div>

  <div class="write" onfocusin={() => (asking = true)}><Composer /></div>
  {#if wide && messages.length === 0}
    <!-- Below the field, so that the field stays where it is. -->
    <div class="ideas">
      {@render questions()}
      <p>
        <button
          type="button"
          class="m-btn quiet"
          onclick={() => void commands.get("showExplorer").run()}
        >
          Browse tables
        </button>
        <button type="button" class="m-btn quiet" onclick={() => void commands.get("newTab").run()}>
          New SQL tab
        </button>
      </p>
    </div>
  {/if}
</div>

<style>
  .agent {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    height: var(--top-h, 44px);
    flex: none;
    padding: 0 8px 0 16px;
    border-bottom: 1px solid var(--mirno-rule);
  }
  .title {
    flex: 1;
    min-width: 0;
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .wide .title {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
  }
  .new {
    color: var(--mirno-info);
    font-size: var(--mirno-text-meta);
  }
  .messages {
    /* Hidden text in a message scrolls with it. */
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 16px;
    display: grid;
    /* As wide as the pane, never as wide as the longest line in it. */
    grid-template-columns: minmax(0, 1fr);
    gap: 16px;
    align-content: start;
  }
  .starter h2 {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
  }
  .starter p {
    margin: 4px 0 8px;
    color: var(--mirno-muted);
  }
  .questions {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 4px;
  }
  .questions .m-btn {
    padding-block: var(--mirno-space-1);
    font-weight: 400;
    text-align: left;
    white-space: normal;
  }
  /* With the window to itself the conversation is one column in the middle of it. */
  .wide .messages {
    padding-inline: max(12px, (100% - var(--column)) / 2);
  }
  .wide .write,
  .ideas {
    box-sizing: border-box;
    flex: none;
    width: 100%;
    max-width: calc(var(--column) + 24px);
    margin-inline: auto;
  }
  .ideas {
    display: grid;
    gap: 8px;
    padding: 8px 12px 16px;
  }
  .ideas p {
    margin: 0;
  }
  /* The start: heading, field and ideas hang from one height, so the field never moves. */
  .wide.blank {
    overflow: auto;
  }
  .wide.blank .messages {
    flex: none;
    overflow: visible;
    padding-top: clamp(16px, 16vh, 160px);
    padding-bottom: 8px;
  }
</style>
