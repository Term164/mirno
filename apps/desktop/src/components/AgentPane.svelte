<script lang="ts">
  import { PanelRightClose, X } from "@lucide/svelte";
  import { unknownKind } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { tick } from "svelte";
  import { useApp, useUi } from "../context";
  import { prefs } from "../lib/prefs.svelte";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { suggestQuestions } from "../lib/suggest";
  import Composer from "./Composer.svelte";
  import IconButton from "./IconButton.svelte";
  import MessageView from "./MessageView.svelte";

  interface Props {
    docked: boolean;
    onToggle: () => void;
  }

  let { docked, onToggle }: Props = $props();
  const app = useApp();
  const ui = useUi();
  const commands = useCommands();

  let scroller: HTMLDivElement;
  let pinned = true;

  const provider = $derived(app.selectedProvider);
  const conversation = $derived(app.threads.activeConversation);
  const messages = $derived(conversation?.messages ?? []);
  const catalog = $derived(
    app.connections.catalogs.get(app.promptConnection?.id ?? "")?.catalog ?? null,
  );
  const suggestions = $derived(suggestQuestions(catalog));
  const online = $derived(provider?.status.kind === "ready");

  const statusText = $derived.by(() => {
    const status = provider?.status;
    if (!status) return "No provider";
    switch (status.kind) {
      case "ready":
        return "Ready";
      case "notInstalled":
        return "Not installed";
      case "notAuthenticated":
        return "Not signed in";
      case "unsupportedVersion":
        return "Unsupported version";
      case "unavailable":
        return "Unavailable";
      default:
        return unknownKind(status, "Unavailable", "provider status");
    }
  });

  function onScroll(): void {
    pinned = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 48;
  }

  $effect(() => {
    void conversation?.messages;
    if (pinned) void tick().then(() => (scroller.scrollTop = scroller.scrollHeight));
  });

  function setProvider(id: string): void {
    prefs.setProvider(id, null);
  }
</script>

<div class="agent">
  <header class="head">
    <div class="who">
      <label class="mirno-sr-only" for="provider-select">Provider</label>
      <select
        id="provider-select"
        title={provider?.name}
        value={provider?.id ?? ""}
        onchange={(e) => setProvider(e.currentTarget.value)}
        disabled={app.providers.length === 0}
      >
        {#each app.providers as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
      </select>
      {#if provider && provider.models.length > 0}
        <label class="mirno-sr-only" for="model-select">Model</label>
        <select
          id="model-select"
          value={app.selectedModel ?? ""}
          onchange={(e) => prefs.setProvider(provider.id, e.currentTarget.value)}
        >
          {#each provider.models as model (model)}<option value={model}>{model}</option>{/each}
        </select>
      {/if}
      <span class={["status", online && "online"]}>
        <span class="dot" aria-hidden="true"></span>{statusText}
      </span>
    </div>
    <IconButton
      icon={docked ? PanelRightClose : X}
      label={docked ? "Collapse agent pane" : "Close agent pane"}
      shortcut={commands.get("toggleAgent").shortcutLabel ?? undefined}
      onclick={onToggle}
    />
  </header>

  {#if provider}
    <p class={["disclosure", provider.leavesDevice && "leaves"]}>
      {#if provider.leavesDevice}
        <strong>Data you allow is sent to {provider.name}, which runs off this device.</strong>
      {:else}
        Runs on this device. Nothing is sent elsewhere.
      {/if}
      {#if provider.disclosure}{provider.disclosure}{/if}
    </p>
  {/if}

  <div
    class="messages"
    bind:this={scroller}
    onscroll={onScroll}
    role="log"
    aria-label="Conversation"
    aria-live="off"
  >
    {#if provider && provider.status.kind !== "ready"}
      <StateNotice
        tone="review"
        title="{provider.name} is not ready"
        body={provider.status.kind === "unavailable" ||
        provider.status.kind === "unsupportedVersion"
          ? provider.status.reason
          : provider.status.kind === "notInstalled"
            ? "It is not installed on this device."
            : "Sign in to it in its own app."}
        actions={[{ label: "Open provider setup", onclick: () => ui.openSettings("providers") }]}
      />
    {:else if app.providers.length === 0}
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
        <h2>Ask about {app.promptConnection?.name ?? "your data"}</h2>
        <p>
          The agent can read what you allow, run read-only queries and draw charts. It cannot change
          data, and each access is asked for first.
        </p>
        {#if suggestions.length > 0}
          <ul>
            {#each suggestions as suggestion (suggestion)}
              <li>
                <button
                  type="button"
                  onclick={() => (
                    (app.threads.composerText = suggestion),
                    ui.composerFocus.request()
                  )}
                >
                  {suggestion}
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    {/if}
  </div>

  <Composer />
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
  .who {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  select {
    flex: 0 1 auto;
    min-width: 0;
    min-height: 28px;
    padding: 0 4px;
    text-overflow: ellipsis;
    border: 1px solid transparent;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-ink);
    font-weight: 600;
  }
  select:hover:not(:disabled) {
    border-color: var(--mirno-edge);
  }
  .status {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex: none;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    white-space: nowrap;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    border: 2px solid currentColor;
    box-sizing: border-box;
  }
  .status.online {
    color: var(--mirno-success, var(--mirno-accent));
  }
  .status.online .dot {
    background: currentColor;
  }
  .disclosure {
    margin: 0;
    padding: 6px 16px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    border-bottom: 1px solid var(--mirno-rule);
  }
  .disclosure.leaves {
    color: var(--mirno-ink);
    background: var(--mirno-review-wash, var(--mirno-header-fill));
  }
  .messages {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 16px;
    display: grid;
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
  .starter ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 4px;
  }
  .starter button {
    width: 100%;
    min-height: 28px;
    padding: 4px 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    text-align: left;
  }
  .starter button:hover {
    background: var(--mirno-hover);
  }
</style>
