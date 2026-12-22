<script lang="ts">
  import { ProvenanceLine, SqlView } from "@mirno/views";
  import { useApp } from "../context";
  import type { QueryTab } from "../lib/state/tabs.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const app = useApp();

  const connection = $derived(app.connection(tab.connectionId));
  const version = $derived(tab.active);
  const result = $derived(tab.activeResult);
  const targetName = $derived(connection?.name ?? "Unknown connection");
  // The editor already shows this version's SQL, so it is shown once: View SQL goes to the editor.
  const sameSql = $derived(version !== null && version.sql === tab.sql);

  function toggleSql(): void {
    if (sameSql) tab.focus.request();
    else tab.sqlOpen = !tab.sqlOpen;
  }

  function origin(): string {
    if (!version?.messageId) return "you";
    for (const conversation of app.threads.conversations.values()) {
      const message = conversation.messages.find((m) => m.id === version.messageId);
      if (message) return message.author ?? "an agent";
    }
    return "an agent";
  }

  async function openSource(): Promise<void> {
    const threadId = tab.artifact.threadId;
    if (threadId) await app.threads.open(threadId);
  }
</script>

{#if version}
  <div class="prov">
    <ProvenanceLine
      version={version.version}
      {targetName}
      revision={result?.summary?.target.revision ?? tab.artifact.target.revision}
      generatedAt={result?.summary?.executedAt ?? version.createdAt}
      origin={version.messageId ? origin() : null}
      note={version.note}
      sqlOpen={tab.sqlOpen && !sameSql}
      onToggleSql={toggleSql}
      onOpenMessage={version.messageId && tab.artifact.threadId
        ? () => void openSource()
        : undefined}
    />
    {#if tab.sqlOpen && !sameSql && connection}
      <div class="sqlbox">
        <SqlView
          sql={version.sql}
          dialect={connection.dialect}
          label="SQL for version {version.version}"
        />
        <button type="button" class="load" onclick={() => tab.setSql(version.sql)}>
          Load this SQL into the editor
        </button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .prov {
    flex: none;
    padding: 4px 20px 8px;
    border-top: 1px solid var(--mirno-rule);
  }
  .sqlbox {
    margin-top: 4px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-canvas);
    max-height: 180px;
    overflow: auto;
  }
  .load {
    margin: 4px 8px 8px;
    min-height: 24px;
    padding: 0 8px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
</style>
