<script lang="ts">
  import { ArrowUp, Paperclip, Square, X } from "@lucide/svelte";
  import { defaults } from "@mirno/contracts";
  import { StateNotice, TargetBadge } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { NEXT_ACTION_LABELS } from "../lib/next-actions";
  import { prefs } from "../lib/prefs.svelte";

  const app = useApp();
  const ui = useUi();

  let area: HTMLTextAreaElement;
  const provider = $derived(app.selectedProvider);
  const ready = $derived(provider?.status.kind === "ready");
  const target = $derived(app.promptConnection);
  const conversation = $derived(app.threads.activeConversation);
  const busy = $derived(conversation?.activeTurn != null);
  const attached = $derived(
    app.threads.attachments.map((id) => {
      for (const tab of app.tabs.queryTabs())
        if (tab.artifactId === id) return { id, title: tab.title };
      return { id, title: "Attached result" };
    }),
  );
  const canSend = $derived(
    ready &&
      target !== null &&
      app.threads.composerText.trim() !== "" &&
      !app.threads.sending &&
      !busy,
  );
  const reason = $derived.by(() => {
    if (!provider) return "No provider is set up.";
    if (provider.status.kind !== "ready") return `${provider.name} is not ready.`;
    if (!target) return "This project has no connection.";
    return null;
  });

  const focusRequests = ui.composerFocus.listener();
  $effect(() => focusRequests.consume(() => area?.focus()));

  $effect(() => {
    void app.threads.composerText;
    if (area) {
      area.style.height = "auto";
      area.style.height = `${Math.min(area.scrollHeight, defaults.composer.maxHeightPx)}px`;
    }
  });

  function onKey(event: KeyboardEvent): void {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      if (canSend) void app.threads.send();
    }
  }
</script>

<div class="composer">
  {#if app.threads.composerError}
    <StateNotice
      tone="production"
      compact
      title={app.threads.composerError.message}
      live="alert"
      actions={app.threads.composerError.nextAction === "openProviderSetup"
        ? [
            {
              label: NEXT_ACTION_LABELS.openProviderSetup ?? "Open provider setup",
              onclick: () => ui.openSettings("providers"),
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
            onclick={() => app.threads.detach(chip.id)}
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
    placeholder="Ask about your data"
    bind:value={app.threads.composerText}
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
        class="send stop"
        onclick={() => void app.threads.stop()}
        disabled={conversation?.stopping}
      >
        <Square size={14} aria-hidden="true" />
        {conversation?.stopping ? "Stopping" : "Stop"}
      </button>
    {:else}
      <button
        type="button"
        class="send"
        disabled={!canSend}
        aria-describedby={reason ? "composer-reason" : undefined}
        onclick={() => void app.threads.send()}
      >
        <ArrowUp size={14} aria-hidden="true" /> Send
      </button>
    {/if}
  </div>
  {#if reason && app.threads.composerText.trim() !== ""}<p id="composer-reason" class="reason">
      {reason}
    </p>{/if}
  <p class="hint">
    Reads run on {target?.name ?? "no connection"}. {prefs.provider === null && provider
      ? ""
      : ""}Enter sends, Shift+Enter adds a line.
  </p>
</div>

<style>
  .composer {
    display: grid;
    gap: 6px;
    padding: 8px 12px 12px;
    border-top: 1px solid var(--mirno-rule);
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
  .send {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 28px;
    padding: 0 12px;
    border: 1px solid var(--mirno-accent);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-accent);
    color: var(--mirno-on-accent);
    font-weight: 600;
  }
  .send:disabled {
    background: var(--mirno-header-fill);
    border-color: var(--mirno-edge);
    color: var(--mirno-muted);
    cursor: not-allowed;
  }
  .send.stop {
    background: var(--mirno-surface);
    color: var(--mirno-ink);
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
    min-height: 24px;
    border: 1px solid var(--mirno-edge);
    border-radius: 12px;
    background: var(--mirno-canvas);
    font-size: var(--mirno-text-meta);
  }
  .chips button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--mirno-muted);
  }
  .chips button:hover {
    background: var(--mirno-active);
  }
  .reason {
    margin: 0;
    color: var(--mirno-review);
    font-weight: 600;
    font-size: var(--mirno-text-meta);
  }
  .hint {
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
