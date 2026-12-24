<script lang="ts">
  import { SqlView, formatUtc } from "@mirno/views";
  import { Popover } from "bits-ui";
  import { useApp, useUi } from "../context";
  import { sameStatement } from "../lib/sql";
  import type { QueryTab } from "../lib/state/tabs.svelte";

  /** Where a result came from, for whoever wants to know. It takes no room until then. */
  let { tab }: { tab: QueryTab } = $props();

  const app = useApp();
  const ui = useUi();
  let shown = $state(false);

  const connection = $derived(app.connection(tab.connectionId));
  const version = $derived(tab.active);
  const summary = $derived(tab.activeResult?.summary ?? null);
  const settingsChanged = $derived(
    connection !== null &&
      connection.revision !== (summary?.target.revision ?? tab.artifact.target.revision),
  );
  const edited = $derived(version !== null && !sameStatement(version.sql, tab.sql));
  const { threadId } = $derived(tab.artifact);

  async function openSource(thread: string): Promise<void> {
    shown = false;
    ui.conversation.request();
    await app.threads.conversations.open(thread);
  }
</script>

{#if version}
  {#if edited}<span>SQL edited since</span>{/if}
  <Popover.Root bind:open={shown}>
    <Popover.Trigger class="m-btn quiet small">Details</Popover.Trigger>
    <Popover.Portal>
      <Popover.Content
        class="mirno-menu mirno-popover"
        align="end"
        sideOffset={4}
        collisionPadding={8}
        aria-label="Where this result came from"
      >
        <dl>
          <dt>Ran</dt>
          <dd>{formatUtc(summary?.executedAt ?? version.createdAt)}</dd>
          <dt>Database</dt>
          <dd>
            {connection?.name ?? tab.removed?.name ?? "Unknown connection"}{settingsChanged
              ? ", before its settings were changed"
              : ""}
          </dd>
          {#if tab.versions.length > 1}
            <dt>Version</dt>
            <dd>{version.version} of {tab.versions.length}</dd>
          {/if}
          {#if version.messageId}
            <dt>Asked by</dt>
            <dd>
              {version.author ?? "An agent"}
              {#if threadId}
                <button
                  type="button"
                  class="m-btn quiet small"
                  onclick={() => void openSource(threadId)}
                >
                  Show conversation
                </button>
              {/if}
            </dd>
          {/if}
          {#if version.note}
            <dt>Note</dt>
            <dd>{version.note}</dd>
          {/if}
        </dl>
        {#if edited && connection}
          <p>These rows came from this SQL, not from what is in the editor now.</p>
          <div class="sql">
            <SqlView
              sql={version.sql}
              dialect={connection.dialect}
              label="SQL for version {version.version}"
            />
          </div>
          <button type="button" class="m-btn small" onclick={() => tab.setSql(version.sql)}>
            Load this SQL into the editor
          </button>
        {/if}
      </Popover.Content>
    </Popover.Portal>
  </Popover.Root>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 4px 16px;
    margin: 0;
  }
  dt {
    color: var(--mirno-muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  p {
    margin: 12px 0 4px;
  }
  .sql {
    max-height: 180px;
    margin-bottom: 8px;
    overflow: auto;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-canvas);
  }
</style>
