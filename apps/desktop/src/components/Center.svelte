<script lang="ts">
  import { PanelLeft, PanelRight } from "@lucide/svelte";
  import { Mark, TargetBadge } from "@mirno/views";
  import { useApp } from "../context";
  import { shortcutLabel } from "../lib/shortcuts";
  import EmptyWorkspace from "./EmptyWorkspace.svelte";
  import IconButton from "./IconButton.svelte";
  import ProposalView from "./ProposalView.svelte";
  import QueryWorkspace from "./QueryWorkspace.svelte";
  import SchemaView from "./SchemaView.svelte";
  import TabStrip from "./TabStrip.svelte";

  interface Props {
    railDocked: boolean;
    agentDocked: boolean;
    railOpen: boolean;
    agentOpen: boolean;
    onToggleRail: () => void;
    onToggleAgent: () => void;
    onNewThread: () => void;
  }

  let { railDocked, agentDocked, railOpen, agentOpen, onToggleRail, onToggleAgent }: Props =
    $props();

  const app = useApp();
  const tab = $derived(app.tabs.active);

  const identity = $derived.by(() => {
    if (!tab) return null;
    const connectionId =
      tab.kind === "proposal"
        ? (app.proposals.list.find((p) => p.id === tab.proposalId)?.target.connectionId ?? null)
        : tab.connectionId;
    const connection = app.connection(connectionId);
    if (!connection) return null;
    return {
      connection,
      differs: app.defaultConnection !== null && app.defaultConnection.id !== connection.id,
    };
  });

  const title = $derived.by(() => {
    if (!tab) return app.project?.name ?? "Mirno";
    if (tab.kind === "query") return tab.title;
    if (tab.kind === "schema") return `Schema · ${app.connection(tab.connectionId)?.name ?? ""}`;
    return app.proposals.list.find((p) => p.id === tab.proposalId)?.title ?? "Change proposal";
  });
</script>

<div class="center">
  <header class="head">
    {#if !railDocked}
      <IconButton
        icon={PanelLeft}
        label="Show project pane"
        shortcut={shortcutLabel("toggleRail")}
        expanded={railOpen}
        onclick={onToggleRail}
      />
      <Mark size={20} />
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
      <IconButton
        icon={PanelRight}
        label="Show agent pane"
        shortcut={shortcutLabel("toggleAgent")}
        expanded={agentOpen}
        onclick={onToggleAgent}
      />
    {/if}
  </header>

  {#if app.tabs.tabs.length > 0}
    <TabStrip />
  {/if}

  <div class="content">
    {#if !tab}
      <EmptyWorkspace />
    {:else if tab.kind === "query"}
      {#key tab.id}
        <QueryWorkspace {tab} />
      {/key}
    {:else if tab.kind === "schema"}
      <SchemaView {tab} />
    {:else}
      <ProposalView {tab} />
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
  .title {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .grow {
    flex: 1;
  }
  .who {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
  }
  .newtabs {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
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
