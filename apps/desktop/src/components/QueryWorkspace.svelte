<script lang="ts">
  import { Bookmark, Copy, History, Play, Square } from "@lucide/svelte";
  import { DropdownMenu } from "bits-ui";
  import {
    StateNotice,
    dialectLabel,
    TargetBadge,
    formatCount,
    formatDuration,
    formatUtc,
  } from "@mirno/views";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { completionSchema } from "../lib/sql";
  import { prefs } from "../lib/prefs.svelte";
  import { EDITOR_MIN_PX, SPLIT_RANGE } from "../lib/layout";
  import { runLabel, type QueryTab } from "../lib/state/tabs.svelte";
  import ParamsPanel from "./ParamsPanel.svelte";
  import ResultsPane from "./ResultsPane.svelte";
  import SqlEditor from "./SqlEditor.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();

  const app = useApp();
  const commands = useCommands();
  const runStatement = $derived(commands.get("runStatement"));
  const runScript = $derived(commands.get("runScript"));
  const cancelQuery = $derived(commands.get("cancelQuery"));
  let host: HTMLDivElement;
  let hostHeight = $state(600);

  const connection = $derived(app.connection(tab.connectionId));
  const editorDialect = $derived(connection?.dialect ?? tab.removed?.dialect ?? null);
  const catalog = $derived(app.connections.catalogs.get(tab.connectionId)?.catalog ?? null);
  const completion = $derived(completionSchema(catalog?.tables ?? []));
  const params = $derived(tab.statementParams);
  const blocked = $derived(app.runner.blockReason(tab));
  const others = $derived(app.projectConnections.filter((c) => c.id !== tab.connectionId));
  const sameRevisionStale = $derived(
    connection !== null && connection.revision !== tab.artifact.target.revision,
  );
  const split = $derived(prefs.layout.editorSplit);

  function setSplit(next: number): void {
    prefs.setLayout({
      ...prefs.layout,
      editorSplit: Math.min(SPLIT_RANGE.max, Math.max(SPLIT_RANGE.min, next)),
    });
  }

  function onSplitPointer(event: PointerEvent): void {
    event.preventDefault();
    const handle = event.currentTarget as HTMLElement;
    handle.setPointerCapture(event.pointerId);
    const top = host.getBoundingClientRect().top;
    const move = (e: PointerEvent) => setSplit((e.clientY - top) / hostHeight);
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
  }

  function onSplitKey(event: KeyboardEvent): void {
    const step = (event.shiftKey ? 64 : 16) / hostHeight;
    if (event.key === "ArrowUp") setSplit(split - step);
    else if (event.key === "ArrowDown") setSplit(split + step);
    else if (event.key === "Home") setSplit(SPLIT_RANGE.min);
    else if (event.key === "End") setSplit(SPLIT_RANGE.max);
    else return;
    event.preventDefault();
  }

  const runDisabled = $derived(blocked !== null);
</script>

<div class="work" bind:this={host} bind:clientHeight={hostHeight}>
  <section
    class="editor-pane"
    style:height="{split * 100}%"
    style:--editor-min="{EDITOR_MIN_PX}px"
    aria-label="SQL"
  >
    {#if tab.removed}
      <div class="banner">
        <StateNotice
          tone="review"
          compact
          title="{tab.removed.name} was removed."
          body="The SQL stays here to read or copy. Nothing can run on it. Use Copy to another connection to run it elsewhere."
          live="status"
        />
      </div>
    {/if}
    {#if tab.isCopy}
      <div class="banner">
        <StateNotice
          tone="info"
          compact
          title="Copied from {app.connection(tab.artifact.copiedFrom)?.name ??
            'another connection'}. This copy has not been run."
          body="Nothing has executed on {connection?.name ??
            'this connection'}. Check the SQL, then press Run."
          live="status"
        />
      </div>
    {/if}
    <p class="dialect">
      SQL <span aria-hidden="true">/</span>
      {editorDialect ? dialectLabel(editorDialect) : ""}
    </p>
    <div class="cm">
      {#if editorDialect}
        <SqlEditor
          value={tab.sql}
          dialect={editorDialect}
          schema={completion.schema}
          defaultSchema={completion.defaultSchema}
          label="SQL for {tab.title} on {connection?.name ??
            tab.removed?.name ??
            'a removed connection'}"
          focus={tab.focus}
          keys={commands.editorKeys}
          running={tab.running}
          onChange={(text) => tab.setSql(text)}
          onSelection={(from, to, head) => {
            tab.selectionFrom = from;
            tab.selectionTo = to;
            tab.cursor = head;
          }}
        />
      {/if}
    </div>

    {#if params.length > 0}
      <ParamsPanel
        {params}
        missingPrompt={tab.missingBindings}
        onChange={(index, param) => tab.setParam(index, param)}
      />
    {/if}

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

        <button
          type="button"
          class="tool"
          onclick={() => void app.queries.saveQuery(tab, tab.title)}
        >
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
  </section>

  <div
    class="hsplit"
    role="slider"
    aria-orientation="horizontal"
    aria-label="Resize editor and results"
    aria-valuenow={Math.round(split * 100)}
    aria-valuemin={Math.round(SPLIT_RANGE.min * 100)}
    aria-valuemax={Math.round(SPLIT_RANGE.max * 100)}
    tabindex="0"
    onpointerdown={onSplitPointer}
    onkeydown={onSplitKey}
  ></div>

  <section class="results" aria-label="Results">
    <ResultsPane {tab} />
  </section>
</div>

<style>
  .work {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  /* The pane is never shorter than its parts: banner, editor at its minimum, parameters and the bar. */
  .editor-pane {
    display: flex;
    flex-direction: column;
    min-height: min-content;
    flex: none;
  }
  .banner {
    padding: 8px 12px 0;
  }
  .dialect {
    padding: 12px 20px 4px;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    color: var(--mirno-muted);
  }
  .cm {
    flex: 1;
    contain: size;
    min-height: var(--editor-min);
  }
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
  .hsplit {
    flex: none;
    height: 9px;
    margin: -4px 0;
    z-index: 5;
    cursor: row-resize;
    position: relative;
    touch-action: none;
  }
  .hsplit::after {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    top: 4px;
    height: 1px;
    background: var(--mirno-rule);
  }
  .hsplit:hover::after,
  .hsplit:focus-visible::after {
    height: 2px;
    top: 3px;
    background: var(--mirno-accent);
  }
  .hsplit:focus-visible {
    outline: none;
  }
  .results {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
</style>
