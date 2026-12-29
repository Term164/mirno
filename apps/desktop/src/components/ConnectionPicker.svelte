<script lang="ts">
  import { defaults, type Connection } from "@mirno/contracts";
  import { Check, ChevronDown, Pencil, Plus } from "@lucide/svelte";
  import { TargetBadge, counted, inert, isComposing, nextIndex } from "@mirno/views";
  import { repeatsEnvironment } from "@mirno/views/plain";
  import { Popover } from "bits-ui";
  import { tick, untrack } from "svelte";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { findConnections, groupByServer } from "../lib/servers";

  /** The current database of the project, and the way to another one. */
  interface Props {
    /** What is shown as chosen. */
    connection: Connection | null;
    /** Says what the choice is for, for a screen reader. */
    purpose: string;
    /** Stands in front of the name. */
    before?: string | undefined;
    side?: "top" | "bottom";
    /** For a narrow place: the name stands above its environment, and nothing else is said. */
    stacked?: boolean;
    class?: string;
  }

  let {
    connection,
    purpose,
    before,
    side = "bottom",
    stacked = false,
    class: triggerClass = "",
  }: Props = $props();

  const app = useApp();
  const commands = useCommands();
  const uid = $props.id();

  let shown = $state(false);
  let text = $state("");
  /** The row that Enter takes. */
  let activeId = $state<string | null>(null);
  let field = $state<HTMLInputElement | undefined>();
  let list = $state<HTMLElement | undefined>();
  let panel = $state<HTMLElement | null>(null);
  /**
   * How high the picker was before the search. It stays that high, because a shorter one would
   * move, or fit on the other side of the button, while the person types.
   */
  let heightPx = $state<number | null>(null);
  // Measured before the list is drawn with the first letters.
  $effect.pre(() => {
    if (text !== "") untrack(() => (heightPx ??= panel?.offsetHeight ?? null));
  });

  const all = $derived(app.projectConnections);
  const searchable = $derived(all.length >= defaults.connectionPicker.searchFrom);
  const groups = $derived(groupByServer(findConnections(all, text)));
  /** In the order of the list, which is not the order of the project. */
  const rows = $derived(groups.flatMap((group) => group.connections));
  const active = $derived(rows.find((row) => row.id === activeId) ?? rows[0]);
  const rowId = (id: string) => `${uid}-${id}`;

  /** Sees to it that the row the keys are on is in view, also after the list was drawn anew. */
  async function show(id: string | null, block: ScrollLogicalPosition = "nearest"): Promise<void> {
    activeId = id;
    await tick();
    document.getElementById(rowId(id ?? ""))?.scrollIntoView({ block });
  }

  function onOpen(event: Event): void {
    event.preventDefault();
    text = "";
    heightPx = null;
    (field ?? list)?.focus();
    void show(connection?.id ?? null, "center");
  }

  function close(): void {
    shown = false;
  }

  function choose(row: Connection | undefined): void {
    if (!row) return;
    close();
    // A tab in front can have another one, which the next question would then go to.
    if (row.id !== app.defaultConnection?.id || row.id !== app.promptConnection?.id)
      void app.chooseConnection(row.id);
  }

  function onKey(event: KeyboardEvent): void {
    if (isComposing(event)) return;
    if (event.key === "Enter") {
      event.preventDefault();
      choose(active);
      return;
    }
    const at = active ? rows.indexOf(active) : 0;
    const next = nextIndex(at, event.key, { count: rows.length, axis: "vertical" });
    if (next === null) return;
    event.preventDefault();
    void show(rows[next]?.id ?? null);
  }

  /** Leaves the picker for something else, which then has the focus. */
  function leaveFor(action: () => unknown): void {
    close();
    void action();
  }
</script>

{#snippet badge(of: Connection)}
  <TargetBadge
    environment={of.environment}
    permission={of.permission}
    snapshotAt={of.snapshotAt ?? null}
  />
{/snippet}

{#snippet row(of: Connection, labelled: boolean)}
  {const said = $derived(!labelled && !of.missing && repeatsEnvironment(of.environment, of.name))}
  <!-- The field above keeps the focus and takes the keys. -->
  <div
    id={rowId(of.id)}
    class={["row", of === active && "active"]}
    role="option"
    tabindex="-1"
    aria-selected={of === active}
    aria-current={of.id === connection?.id ? "true" : undefined}
    onpointermove={() => (activeId = of.id)}
    onpointerdown={(event) => event.preventDefault()}
    onclick={() => choose(of)}
    onkeydown={() => undefined}
  >
    <span class="mirno-menu-check">
      {#if of.id === connection?.id}<Check size={14} aria-hidden="true" />{/if}
    </span>
    <span class="what">
      <!-- A name that only repeats the label is said by the label. -->
      {#if !said}<span class="name">{inert(of.name)}</span>{/if}
      {#if of.missing}<span class="mirno-menu-meta">Not on the server</span>{/if}
      {#if !labelled}<span class="mirno-menu-meta">{@render badge(of)}</span>{/if}
    </span>
  </div>
{/snippet}

<Popover.Root bind:open={shown}>
  <Popover.Trigger class={["connection-pick", triggerClass]} disabled={all.length === 0}>
    {#if connection}
      <TargetBadge
        environment={connection.environment}
        permission={connection.permission}
        snapshotAt={connection.snapshotAt ?? null}
        name={connection.name}
        showName
        {stacked}
        whereOnly={stacked}
        {before}
      />
    {:else}
      <span class="no-database">No database</span>
    {/if}
    <!-- After what is seen, so the spoken name holds all of that. -->
    <span class="mirno-sr-only">. {purpose}</span>
    <ChevronDown size={14} aria-hidden="true" />
  </Popover.Trigger>
  <Popover.Portal>
    <Popover.Content
      class="mirno-menu connection-picker"
      bind:ref={panel}
      style={heightPx === null ? undefined : `--held-height: ${heightPx}px`}
      {side}
      align="start"
      sideOffset={4}
      collisionPadding={8}
      aria-label="Choose a database"
      onOpenAutoFocus={onOpen}
    >
      {#if searchable}
        <input
          class="m-input"
          type="search"
          role="combobox"
          autocomplete="off"
          spellcheck="false"
          placeholder="Search databases"
          aria-label="Search databases"
          aria-expanded="true"
          aria-controls="{uid}-list"
          aria-activedescendant={active ? rowId(active.id) : undefined}
          bind:this={field}
          bind:value={text}
          oninput={() => void show(null)}
          onkeydown={onKey}
        />
      {/if}
      <div
        id="{uid}-list"
        class={["list", rows.length === 0 && "empty"]}
        role="listbox"
        aria-label="Databases"
        tabindex={searchable ? -1 : 0}
        aria-activedescendant={!searchable && active ? rowId(active.id) : undefined}
        bind:this={list}
        onkeydown={onKey}
      >
        {#each groups as group (group.id)}
          {#if group.server === null}
            {#each group.connections as one (one.id)}{@render row(one, false)}{/each}
          {:else}
            <div role="group" aria-labelledby={rowId(`head-${group.id}`)}>
              <div class="head" id={rowId(`head-${group.id}`)}>
                <span class="server">{inert(group.server)}</span>
                {#if group.news > 0}
                  <span>{counted(group.news, "new database", "new databases")}</span>
                {/if}
                {#if group.label}{@render badge(group.label)}{/if}
              </div>
              {#each group.connections as one (one.id)}
                {@render row(one, group.label !== null)}
              {/each}
            </div>
          {/if}
        {/each}
      </div>
      {#if rows.length === 0}
        <p class="none" role="status">No database has this in its name.</p>
      {/if}
      <div class="actions">
        {#if connection?.userDefined && connection.dialect === "postgres"}
          <button
            type="button"
            class="mirno-menu-item"
            onclick={() =>
              leaveFor(() =>
                app.openSetup({
                  projectId: connection.projectId,
                  connectionId: connection.id,
                  otherDatabases: true,
                }),
              )}
          >
            <span class="mirno-menu-check"><Plus size={14} aria-hidden="true" /></span>
            Add databases from this server…
          </button>
        {/if}
        <button
          type="button"
          class="mirno-menu-item"
          onclick={() => leaveFor(() => commands.get("addConnection").run())}
        >
          <span class="mirno-menu-check"><Plus size={14} aria-hidden="true" /></span>
          Add a connection…
        </button>
        {#if connection?.userDefined}
          <button
            type="button"
            class="mirno-menu-item"
            onclick={() => leaveFor(() => app.openConnectionSettings(connection))}
          >
            <span class="mirno-menu-check"><Pencil size={14} aria-hidden="true" /></span>
            <span class="name">Edit {inert(connection.name)}…</span>
          </button>
        {/if}
      </div>
    </Popover.Content>
  </Popover.Portal>
</Popover.Root>

<style>
  :global(.connection-pick) {
    /* Keeps the hidden words inside the button. */
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    max-width: 100%;
    padding: 0 8px;
    border: 1px solid transparent;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
    text-align: left;
  }
  :global(.connection-pick:hover:not(:disabled)) {
    background: var(--mirno-hover);
  }
  :global(.connection-pick:disabled) {
    cursor: not-allowed;
  }
  :global(.connection-pick > svg),
  .no-database {
    flex: none;
  }
  :global(.mirno-menu.connection-picker) {
    display: flex;
    flex-direction: column;
    box-sizing: border-box;
    width: min(360px, var(--bits-popover-content-available-width));
    min-height: min(var(--held-height, 0px), var(--bits-popover-content-available-height));
    max-height: var(--bits-popover-content-available-height);
    overflow: hidden;
  }
  input {
    flex: none;
    margin: 4px 4px 8px;
  }
  .list {
    flex: 1 1 auto;
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
  }
  .row {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 4px 8px;
    border-radius: var(--mirno-radius-control);
    cursor: pointer;
    user-select: none;
  }
  .row.active {
    background: var(--mirno-selected);
  }
  .mirno-menu-check {
    flex: none;
    align-self: center;
  }
  /* What does not fit beside the name goes below it, and never below the check mark. */
  .what {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 8px;
    min-width: 0;
    min-height: var(--mirno-hit);
  }
  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .what .mirno-menu-meta {
    margin-left: 0;
  }
  .what .name {
    margin-right: auto;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 8px;
    padding: 4px 8px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .server {
    margin-right: auto;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .list.empty {
    flex: none;
  }
  .none {
    flex: 1;
    margin: 0;
    padding: 4px 8px;
    color: var(--mirno-muted);
  }
  .actions {
    flex: none;
    margin-top: 4px;
    padding-top: 4px;
    border-top: 1px solid var(--mirno-rule);
  }
  .actions button {
    width: 100%;
    border: 0;
    background: none;
    color: inherit;
    text-align: left;
  }
  .actions button:hover {
    background: var(--mirno-hover);
  }
  .actions button:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: calc(-1 * var(--mirno-ring));
  }
</style>
