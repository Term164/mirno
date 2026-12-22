<script lang="ts">
  import { Bookmark, Copy, History, Play, Square } from "@lucide/svelte";
  import { DropdownMenu } from "bits-ui";
  import { TargetBadge, formatCount, formatDuration, formatUtc } from "@mirno/views";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { runLabel, type QueryTab } from "../lib/state/tabs.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const app = useApp();
  const commands = useCommands();
  const runStatement = $derived(commands.get("runStatement"));
  const runScript = $derived(commands.get("runScript"));
  const cancelQuery = $derived(commands.get("cancelQuery"));

  const connection = $derived(app.connection(tab.connectionId));
  const blocked = $derived(app.runner.blockReason(tab));
  const runDisabled = $derived(blocked !== null);
  const others = $derived(app.projectConnections.filter((c) => c.id !== tab.connectionId));
  const sameRevisionStale = $derived(
    connection !== null && connection.revision !== tab.artifact.target.revision,
  );
</script>

<div class="bar">
  <div class="left">
    <DropdownMenu.Root>
      <DropdownMenu.Trigger
        class="tool"
        disabled={tab.versions.length === 0}
        aria-label="Version history"
      >
        <History size={14} aria-hidden="true" />
        {tab.activeVersion ? `Version ${tab.activeVersion}` : "No versions"}
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content class="mirno-menu" align="start" sideOffset={4}>
          <DropdownMenu.Group>
            <DropdownMenu.GroupHeading class="menu-heading">
              Versions of this tab
            </DropdownMenu.GroupHeading>
            {#each [...tab.versions].reverse() as version (version.version)}
              <DropdownMenu.Item
                class="mirno-menu-item"
                onSelect={() => app.runner.selectVersion(tab, version.version)}
              >
                <span class="vnum">
                  {version.version === tab.activeVersion ? "●" : "○"} v{version.version}
                </span>
                <span class="vmeta">
                  {formatUtc(version.createdAt)}
                  {#if version.result}
                    · {formatCount(version.result.rows)}
                    {version.result.rows === 1 ? "row" : "rows"} · {formatDuration(
                      version.result.elapsedMs,
                    )}{:else}
                    · no result{/if}
                </span>
              </DropdownMenu.Item>
            {/each}
          </DropdownMenu.Group>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>

    <DropdownMenu.Root>
      <DropdownMenu.Trigger
        class="tool"
        disabled={others.length === 0 && !sameRevisionStale}
        aria-label="Copy this tab to another connection"
      >
        <Copy size={14} aria-hidden="true" /> Copy to
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content class="mirno-menu" align="start" sideOffset={4}>
          <DropdownMenu.Group>
            <DropdownMenu.GroupHeading class="menu-heading">
              Creates a copy. Nothing runs.
            </DropdownMenu.GroupHeading>
            {#each others as other (other.id)}
              <DropdownMenu.Item
                class="mirno-menu-item"
                onSelect={() => void app.queries.copyTabTo(tab, other.id)}
              >
                Copy to {other.name}
                <span class="vmeta">
                  <TargetBadge
                    environment={other.environment}
                    permission={other.permission}
                    snapshotAt={other.snapshotAt ?? null}
                  />
                </span>
              </DropdownMenu.Item>
            {/each}
            {#if sameRevisionStale && connection}
              <DropdownMenu.Item
                class="mirno-menu-item"
                onSelect={() => void app.queries.copyTabTo(tab, connection.id)}
              >
                Copy to current revision of {connection.name}
              </DropdownMenu.Item>
            {/if}
          </DropdownMenu.Group>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>

    <button type="button" class="tool" onclick={() => void app.queries.saveQuery(tab, tab.title)}>
      <Bookmark size={14} aria-hidden="true" /> Save
    </button>
    {#if tab.saveError}<span class="problem" role="alert">{tab.saveError.message}</span>{/if}
  </div>

  <div class="right">
    {#if runDisabled && !tab.running && blocked}
      <span class="reason" id="run-reason-{tab.id}">{blocked}</span>
      {#if connection && (connection.status.kind === "disconnected" || connection.status.kind === "failed")}
        <button
          type="button"
          class="tool"
          onclick={() => void app.connections.connect(connection.id)}
        >
          Reconnect
        </button>
      {/if}
    {/if}
    <button
      type="button"
      class="tool secondary"
      disabled={runScript.disabled !== undefined || tab.running}
      onclick={() => void runScript.run()}
      title="Runs the whole editor text. {runScript.shortcutLabel}"
    >
      Run script
    </button>
    {#if tab.running}
      <button
        type="button"
        class="run stop"
        onclick={() => void cancelQuery.run()}
        aria-label="Stop the running query. {cancelQuery.shortcutLabel}"
      >
        <Square size={14} aria-hidden="true" /> Stop
      </button>
    {:else}
      <button
        type="button"
        class="run"
        disabled={runDisabled}
        aria-describedby={runDisabled ? `run-reason-${tab.id}` : undefined}
        title="{runStatement.shortcutLabel} runs the selection or the statement under the cursor"
        onclick={() => void runStatement.run()}
      >
        <Play size={14} aria-hidden="true" />
        {connection ? runLabel(connection) : "Run"}
      </button>
    {/if}
  </div>
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex: none;
    padding: 8px 12px;
  }
  .left,
  .right {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .right {
    flex-wrap: wrap;
    justify-content: flex-end;
  }
  :global(.tool) {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 28px;
    padding: 0 8px;
    border: 1px solid transparent;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
    font-weight: 500;
    white-space: nowrap;
  }
  :global(.tool:hover:not(:disabled)) {
    background: var(--mirno-hover);
    color: var(--mirno-ink);
  }
  :global(.tool:disabled) {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .secondary {
    border-color: var(--mirno-edge);
    color: var(--mirno-ink);
  }
  .run {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 32px;
    padding: 0 16px;
    border: 1px solid var(--mirno-accent);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-accent);
    color: var(--mirno-on-accent);
    font-weight: 600;
    transition: filter var(--mirno-duration-hover);
  }
  .run:hover:not(:disabled) {
    filter: brightness(0.95);
  }
  .run:disabled {
    background: var(--mirno-header-fill);
    border-color: var(--mirno-edge);
    color: var(--mirno-muted);
    cursor: not-allowed;
  }
  .run.stop {
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    border-color: var(--mirno-edge);
  }
  .reason {
    color: var(--mirno-review);
    font-weight: 600;
    font-size: var(--mirno-text-meta);
  }
  .problem {
    color: var(--mirno-production);
    font-size: var(--mirno-text-meta);
  }
  .vnum {
    font-family: var(--mirno-font-mono);
  }
  .vmeta {
    margin-left: auto;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
