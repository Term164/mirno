<script lang="ts">
  import { ArrowUp, Paperclip, Square, X } from "@lucide/svelte";
  import { defaults } from "@mirno/contracts";
  import { StateNotice, TargetBadge, isComposing } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { NEXT_ACTION_LABELS } from "../lib/next-actions";
  import { providerStatusText } from "../lib/rules/provider";
  import ModelPicker from "./ModelPicker.svelte";
  import ProviderDisclosure from "./ProviderDisclosure.svelte";
  import SummaryOffer from "./SummaryOffer.svelte";

  const app = useApp();
  const ui = useUi();

  let area: HTMLTextAreaElement;
  const provider = $derived(app.providers.selected);
  const statusText = $derived(providerStatusText(provider?.status));
  const ready = $derived(provider?.status.kind === "ready");
  const target = $derived(app.promptConnection);
  const conversation = $derived(app.threads.conversations.active);
  const busy = $derived(conversation?.activeTurn != null);
  const attached = $derived(
    app.threads.composer.attachments.map((id) => {
      for (const tab of app.tabs.queryTabs())
        if (tab.artifactId === id) return { id, title: tab.title };
      return { id, title: "Attached result" };
    }),
  );
  const canSend = $derived(
    ready &&
      target !== null &&
      target.agentReads !== "never" &&
      app.threads.composer.text.trim() !== "" &&
      !app.threads.composer.sending &&
      !busy,
  );
  const reason = $derived.by(() => {
    if (!provider) return "No provider is set up.";
    if (provider.status.kind !== "ready") return `${provider.name} is not ready.`;
    if (!target) return "This project has no connection.";
    return null;
  });

  const closed = $derived(target?.agentReads === "never" ? target : null);

  $effect(() => ui.composerFocus.consume(() => area?.focus()));

  $effect(() => {
    void app.threads.composer.text;
    if (area) {
      area.style.height = "auto";
      area.style.height = `${Math.min(area.scrollHeight, defaults.composer.maxHeightPx)}px`;
    }
  });

  function onKey(event: KeyboardEvent): void {
    if (event.key === "Enter" && !event.shiftKey && !isComposing(event)) {
      event.preventDefault();
      if (canSend) void app.threads.composer.send();
      return;
    }
    if (event.shiftKey || event.altKey || event.metaKey || event.ctrlKey || isComposing(event))
      return;
    // From the first line up, and from the last line down. Between them the caret moves.
    const { value, selectionStart, selectionEnd } = area;
    const before = event.key === "ArrowUp" && !value.slice(0, selectionStart).includes("\n");
    const after = event.key === "ArrowDown" && !value.slice(selectionEnd).includes("\n");
    if ((before || after) && app.threads.composer.recall(before ? "before" : "after"))
      event.preventDefault();
  }
</script>

<div class="composer">
  {#if app.threads.composer.error}
    <StateNotice
      tone="production"
      compact
      title={app.threads.composer.error.message}
      live="alert"
      actions={app.threads.composer.error.nextAction === "openProviderSetup"
        ? [
            {
              label: NEXT_ACTION_LABELS.openProviderSetup ?? "Open provider setup",
              onclick: () => ui.openSettings("providers"),
            },
          ]
        : []}
    />
  {/if}
  {#if conversation?.loaded && !busy && !app.threads.composer.sending && provider && ready}
    <SummaryOffer threadId={conversation.threadId} {provider} />
  {/if}
  {#if closed}
    <StateNotice
      tone="neutral"
      compact
      title="Agents cannot use {closed.name}."
      body="You decided that for this connection."
      actions={closed.userDefined
        ? [
            {
              label: "Connection settings",
              onclick: () => void app.openConnectionSettings(closed),
            },
          ]
        : []}
    />
  {/if}
  {#if attached.length > 0}
    <ul class="chips" aria-label="Attached context">
      {#each attached as chip (chip.id)}
        <li>
          <Paperclip size={12} aria-hidden="true" />
          <span>{chip.title}</span>
          <button
            type="button"
            aria-label="Remove {chip.title} from the message"
            onclick={() => app.threads.composer.detach(chip.id)}
          >
            <X size={12} aria-hidden="true" />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  <textarea
    bind:this={area}
    rows="2"
    aria-label="Message the agent"
    placeholder="Write a question"
    bind:value={app.threads.composer.text}
    onkeydown={onKey}></textarea>
  <div class="row">
    <div class="target">
      {#if target}
        <TargetBadge
          environment={target.environment}
          permission={target.permission}
          snapshotAt={target.snapshotAt ?? null}
          name={target.name}
          showName
        />
      {/if}
    </div>
    {#if busy}
      <button
        type="button"
        class="m-btn stop"
        onclick={() => void app.threads.composer.stop()}
        disabled={conversation?.stopping}
      >
        <Square size={14} aria-hidden="true" />
        {conversation?.stopping ? "Stopping" : "Stop"}
      </button>
    {:else}
      <button
        type="button"
        class="m-btn primary"
        disabled={!canSend}
        aria-describedby={reason ? "composer-reason" : undefined}
        title="Enter sends, Shift+Enter adds a line."
        onclick={() => void app.threads.composer.send()}
      >
        <ArrowUp size={14} aria-hidden="true" /> Send
      </button>
    {/if}
  </div>
  {#if reason && app.threads.composer.text.trim() !== ""}<p id="composer-reason" class="reason">
      {reason}
    </p>{/if}
  <div class="via">
    {#if provider}
      <p class="disclosure">
        <ProviderDisclosure {provider} />
      </p>
    {/if}
    <div class="who">
      {#if !ready}<span class="status">{statusText}</span>{/if}
      <ModelPicker />
    </div>
  </div>
</div>

<style>
  .composer {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
    padding: 8px 12px 12px;
  }
  textarea {
    resize: none;
    padding: 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    line-height: var(--mirno-leading-chat);
    min-height: 56px;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .target {
    min-width: 0;
  }
  .stop {
    border-color: var(--mirno-ink);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .chips li {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0 4px 0 8px;
    min-height: var(--mirno-hit);
    border: 1px solid var(--mirno-edge);
    border-radius: 12px;
    background: var(--mirno-canvas);
    font-size: var(--mirno-text-meta);
  }
  .chips button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--mirno-hit);
    height: var(--mirno-hit);
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--mirno-muted);
  }
  .chips button:hover {
    background: var(--mirno-active);
  }
  .via {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0 12px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .disclosure {
    flex: 1 1 24ch;
    margin: 0;
  }
  .who {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }
  .status {
    color: var(--mirno-review);
    font-weight: 600;
  }
  .reason {
    margin: 0;
    color: var(--mirno-review);
    font-weight: 600;
    font-size: var(--mirno-text-meta);
  }
</style>
