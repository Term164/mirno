<script lang="ts">
  import { MessageSquare } from "@lucide/svelte";
  import { TargetBadge } from "@mirno/views";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import EmptyWorkspace from "./EmptyWorkspace.svelte";
  import PaneLead from "./PaneLead.svelte";
  import { viewOf } from "./tab-views";
  import TabStrip from "./TabStrip.svelte";

  interface Props {
    railDocked: boolean;
    agentDocked: boolean;
    railOpen: boolean;
    agentOpen: boolean;
  }

  let { railDocked, agentDocked, railOpen, agentOpen }: Props = $props();

  const app = useApp();
  const commands = useCommands();
  const toggleAgent = $derived(commands.get("toggleAgent"));
  const askAgent = $derived(commands.get("askAgent"));
  const tab = $derived(app.tabs.active);

  /** A first question here is about what is in front, so that goes along. It can be taken off. */
  function ask(): void {
    const { activeQuery } = app.tabs;
    const starts = app.threads.conversations.active === null;
    const about = starts && activeQuery !== null && activeQuery.versions.length > 0;
    void commands.get(about ? "attachSelection" : "askAgent").run();
  }

  const identity = $derived.by(() => {
    if (!tab) return null;
    const connection = app.connection(tab.connectionOf(app.tabLookup));
    if (!connection) return null;
    return {
      connection,
      differs: app.defaultConnection !== null && app.defaultConnection.id !== connection.id,
    };
  });

  const title = $derived.by(() => {
    return tab ? tab.label(app.tabLookup) : (app.project?.name ?? "Mirno");
  });
</script>

<div class="center">
  <header class="head">
    {#if !railDocked}
      <PaneLead {railOpen} />
    {/if}
    <h1 class="title" {title}>{title}</h1>
    <span class="grow"></span>
    {#if identity}
      <div class="who">
        {#if identity.differs && app.defaultConnection}
          <span
            class="newtabs"
            title="Where the next new tab will start. This tab keeps its own target."
          >
            New tabs · {app.defaultConnection.name}
          </span>
          <span class="div" aria-hidden="true">/</span>
        {/if}
        <TargetBadge
          environment={identity.connection.environment}
          permission={identity.connection.permission}
          snapshotAt={identity.connection.snapshotAt ?? null}
          name={identity.connection.name}
          showName
        />
      </div>
    {/if}
    {#if !agentDocked}
      <button
        type="button"
        class="m-btn"
        aria-label={askAgent.label}
        aria-expanded={agentOpen}
        title="{askAgent.label}. {toggleAgent.shortcutLabel} shows or hides the pane."
        onclick={() => (agentOpen ? void toggleAgent.run() : ask())}
      >
        <MessageSquare size={14} aria-hidden="true" /> Ask
      </button>
    {/if}
  </header>

  {#if app.tabs.tabs.length > 0}
    <TabStrip />
  {/if}

  <div class="content">
    {#if !tab}
      <EmptyWorkspace />
    {:else}
      {#key tab.id}
        {const View = $derived(viewOf(tab))}
        <View {tab} />
      {/key}
    {/if}
  </div>
</div>

<style>
  .center {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    height: var(--top-h, 44px);
    flex: none;
    padding: 0 12px 0 20px;
    border-bottom: 1px solid var(--mirno-rule);
  }
  /* The title gives way first, then the name of the connection. */
  .title {
    flex: 0 10000 auto;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 8ch;
  }
  .grow {
    flex: 1;
  }
  .who {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 0 1 auto;
    min-width: 0;
  }
  /* Gives way before the target of the tab does. */
  .newtabs {
    flex: 0 4 auto;
    min-width: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .div {
    color: var(--mirno-muted);
  }
  .content {
    flex: 1;
    min-height: 0;
    background: var(--mirno-surface);
  }
</style>
