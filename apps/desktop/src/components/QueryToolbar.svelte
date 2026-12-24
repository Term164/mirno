<script lang="ts">
  import { Bookmark, BookmarkCheck, Copy, History, Play, Square } from "@lucide/svelte";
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
  const cancelQuery = $derived(commands.get("cancelQuery"));

  const proposeChange = $derived(commands.get("proposeChange"));

  const connection = $derived(app.connection(tab.connectionId));
  const shownVersion = $derived(tab.activeVersion ? `Version ${tab.activeVersion}` : "No versions");
  const runName = $derived(connection ? runLabel(connection) : "Run");
  const blocked = $derived(app.runner.blockReason(tab));
  const runDisabled = $derived(blocked !== null);
  const others = $derived(app.projectConnections.filter((c) => c.id !== tab.connectionId));
  /** Stays until the text is changed, so the answer to Save does not flash by. */
  const saved = $derived(tab.savedSql !== null && tab.savedSql === tab.sql);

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
        aria-label="{shownVersion}. Version history"
      >
        <History size={14} aria-hidden="true" />
        {shownVersion}
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content class="mirno-menu" align="start" sideOffset={4}>
          <DropdownMenu.Group>
            <DropdownMenu.GroupHeading class="mirno-menu-heading">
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
        aria-label="Copy to another connection"
      >
        <Copy size={14} aria-hidden="true" /> Copy to
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content class="mirno-menu" align="start" sideOffset={4}>
          <DropdownMenu.Group>
            <DropdownMenu.GroupHeading class="mirno-menu-heading">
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

    <button
      type="button"
      class="tool"
      title={saved
        ? "This text is in Saved. Change it to save again."
        : "Keeps this text in Saved, under the name of the tab."}
      onclick={() => void app.queries.saveQuery(tab, tab.title)}
    >
      {#if saved}
        <BookmarkCheck size={14} aria-hidden="true" /> Saved
      {:else}
        <Bookmark size={14} aria-hidden="true" /> Save
      {/if}
    </button>
    {#if tab.saveError}<span class="problem" role="alert">{tab.saveError.message}</span>{/if}
    {#if tab.closing.problem}<span class="problem">{tab.closing.problem}</span>{/if}
  </div>

  <div class="right">
    {#if runDisabled && !tab.busy && blocked}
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
    {#if tab.writeAtCaret}
      <button
        type="button"
        class="tool secondary"
        disabled={proposeChange.disabled !== undefined}
        onclick={() => void proposeChange.run()}
        title="Shows which rows would change. Nothing is saved until you approve it."
      >
        Review change
      </button>
    {/if}
    {#if tab.busy}
      <button
        type="button"
        class="m-btn run"
        onclick={() => void cancelQuery.run()}
        aria-label="Stop the running query. {cancelQuery.shortcutLabel}"
      >
        <Square size={14} aria-hidden="true" /> Stop
      </button>
    {:else}
      <button
        type="button"
        class="m-btn primary run"
        disabled={runDisabled}
        aria-describedby={runDisabled ? `run-reason-${tab.id}` : undefined}
        title="{runName}. {runStatement.shortcutLabel} runs the selection or the statement under the cursor"
        onclick={() => void runStatement.run()}
      >
        <Play size={14} aria-hidden="true" />
        <span class="run-name">{runName}</span>
      </button>
    {/if}
  </div>
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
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
    flex: 1 1 auto;
    flex-wrap: wrap;
    justify-content: flex-end;
  }
  .bar :global(.tool) {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: var(--mirno-row-height);
    padding: 0 8px;
    border: 1px solid transparent;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
    font-weight: 500;
    white-space: nowrap;
  }
  .bar :global(.tool:hover:not(:disabled)) {
    background: var(--mirno-hover);
    color: var(--mirno-ink);
  }
  .bar :global(.tool:disabled) {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .bar .secondary {
    border-color: var(--mirno-edge);
    color: var(--mirno-ink);
  }
  .run {
    min-height: 32px;
    max-width: 100%;
    padding-inline: var(--mirno-space-4);
  }
  .run-name {
    max-width: 32ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
