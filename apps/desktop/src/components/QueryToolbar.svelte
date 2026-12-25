<script lang="ts">
  import { Bookmark, BookmarkCheck, Copy, FoldVertical, History } from "@lucide/svelte";
  import { DropdownMenu } from "bits-ui";
  import { TargetBadge, formatCount, formatDuration, formatUtc } from "@mirno/views";
  import { useApp } from "../context";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import IconButton from "./IconButton.svelte";
  import RunControls from "./RunControls.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const app = useApp();
  const connection = $derived(app.connection(tab.connectionId));
  const others = $derived(app.projectConnections.filter((c) => c.id !== tab.connectionId));
  /** Stays until the text is changed, so the answer to Save does not flash by. */
  const saved = $derived(tab.savedSql !== null && tab.savedSql === tab.sql);

  const sameRevisionStale = $derived(
    connection !== null && connection.revision !== tab.artifact.target.revision,
  );
</script>

<div class="bar">
  <div class="left">
    <!-- One version is no history. The line under the result names it. -->
    {#if tab.versions.length > 1}
      <DropdownMenu.Root>
        <DropdownMenu.Trigger
          class="tool"
          aria-label="Version {tab.activeVersion}. Version history"
        >
          <History size={14} aria-hidden="true" />
          Version {tab.activeVersion}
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
    {/if}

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
    {#if tab.canFold}
      <IconButton
        icon={FoldVertical}
        label="Show the SQL on one line"
        onclick={() => (tab.sqlView.folded = true)}
      />
    {/if}
    {#if tab.saveError}<span class="problem" role="alert">{tab.saveError.message}</span>{/if}
    {#if tab.closing.problem}<span class="problem">{tab.closing.problem}</span>{/if}
  </div>

  <RunControls {tab} />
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
  .left {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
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
