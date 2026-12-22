<script lang="ts">
  import { Dialog } from "bits-ui";
  import { useApp, useUi } from "../context";
  import { shortcutLabel } from "../lib/shortcuts";
  import { previewQuery } from "../lib/sql";

  interface Props {
    onNewThread: () => void;
    onAttach: () => void;
    onToggle: (pane: "rail" | "agent") => void;
  }

  let { onNewThread, onAttach, onToggle }: Props = $props();
  const app = useApp();
  const ui = useUi();

  interface Command {
    id: string;
    label: string;
    hint?: string;
    disabled?: string | undefined;
    run: () => void | Promise<void>;
  }

  let query = $state("");
  let active = $state(0);

  const commands = $derived.by((): Command[] => {
    const tab = app.tabs.activeQuery;
    const list: Command[] = [
      {
        id: "run",
        label: tab
          ? `Run statement on ${app.connection(tab.connectionId)?.name ?? ""}`
          : "Run statement",
        hint: shortcutLabel("runStatement"),
        disabled: tab ? (app.runner.blockReason(tab) ?? undefined) : "Open a SQL tab first.",
        run: () => void (tab && app.runner.run(tab, "statement")),
      },
      {
        id: "script",
        label: "Run whole script",
        hint: shortcutLabel("runScript"),
        disabled: tab ? (app.runner.blockReason(tab) ?? undefined) : "Open a SQL tab first.",
        run: () => void (tab && app.runner.run(tab, "script")),
      },
      {
        id: "cancel",
        label: "Stop the running query",
        hint: shortcutLabel("cancelQuery"),
        disabled: tab?.running ? undefined : "Nothing is running.",
        run: () => void (tab && app.runner.cancel(tab)),
      },
      {
        id: "add-connection",
        label: "Add a connection",
        run: () => void app.openSetup({ projectId: app.addTarget }),
      },
      { id: "new-tab", label: "New SQL tab", run: () => void app.queries.newQueryTab() },
      { id: "new-thread", label: "New thread", hint: shortcutLabel("newThread"), run: onNewThread },
      {
        id: "attach",
        label: "Attach this tab to the message",
        hint: shortcutLabel("attachSelection"),
        disabled: tab ? undefined : "Open a SQL tab first.",
        run: onAttach,
      },
      {
        id: "rail",
        label: "Toggle project pane",
        hint: shortcutLabel("toggleRail"),
        run: () => onToggle("rail"),
      },
      {
        id: "agent",
        label: "Toggle agent pane",
        hint: shortcutLabel("toggleAgent"),
        run: () => onToggle("agent"),
      },
      { id: "explorer", label: "Show Explorer", run: () => (ui.railView = "explorer") },
      { id: "threads", label: "Show Threads", run: () => (ui.railView = "threads") },
      { id: "settings", label: "Open Settings", run: () => ui.openSettings() },
      { id: "providers", label: "Open provider setup", run: () => ui.openSettings("providers") },
    ];
    for (const connection of app.projectConnections) {
      list.push({
        id: `schema:${connection.id}`,
        label: `Open schema of ${connection.name}`,
        run: () => void app.queries.openSchema(connection.id),
      });
      if (connection.userDefined) {
        list.push({
          id: `edit:${connection.id}`,
          label: `Edit connection ${connection.name}`,
          run: () =>
            void app.openSetup({ projectId: connection.projectId, connectionId: connection.id }),
        });
      }
      if (connection.id !== tab?.connectionId) {
        list.push({
          id: `default:${connection.id}`,
          label: `New tabs start on ${connection.name}`,
          hint: "Open tabs stay put",
          run: () => void app.setDefaultConnection(connection.id),
        });
      }
      const catalog = app.connections.catalogs.get(connection.id)?.catalog;
      for (const table of catalog?.tables ?? []) {
        list.push({
          id: `table:${connection.id}:${table.schema}.${table.name}`,
          label: `Query ${table.name} on ${connection.name}`,
          run: () =>
            void app.queries.newQueryTab({
              connectionId: connection.id,
              sql: previewQuery(connection.dialect, table.schema, table.name),
              title: table.name,
            }),
        });
      }
    }
    for (const thread of app.threads.list.slice(0, 20)) {
      list.push({
        id: `thread:${thread.id}`,
        label: `Open thread: ${thread.title}`,
        run: () => void app.threads.open(thread.id),
      });
    }
    return list;
  });

  const filtered = $derived.by(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    return commands.filter((c) => words.every((w) => c.label.toLowerCase().includes(w)));
  });

  $effect(() => {
    void query;
    active = 0;
  });

  $effect(() => {
    if (ui.paletteOpen) query = "";
  });

  async function execute(command: Command | undefined): Promise<void> {
    if (!command || command.disabled) return;
    ui.paletteOpen = false;
    await command.run();
  }

  function onKey(event: KeyboardEvent): void {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      active = Math.min(filtered.length - 1, active + 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      active = Math.max(0, active - 1);
    } else if (event.key === "Enter") {
      event.preventDefault();
      void execute(filtered[active]);
    }
  }
</script>

<Dialog.Root bind:open={ui.paletteOpen}>
  <Dialog.Portal>
    <Dialog.Overlay class="mirno-overlay" />
    <Dialog.Content class="palette" aria-label="Command palette">
      <Dialog.Title class="mirno-sr-only">Command palette</Dialog.Title>
      <Dialog.Description class="mirno-sr-only">
        Type to filter commands. Arrow keys choose, Enter runs.
      </Dialog.Description>
      <input
        class="q"
        role="combobox"
        aria-expanded="true"
        aria-controls="palette-list"
        aria-activedescendant={filtered[active] ? `cmd-${filtered[active]?.id}` : undefined}
        aria-label="Search commands"
        placeholder="Type a command"
        bind:value={query}
        onkeydown={onKey}
      />
      <ul id="palette-list" role="listbox" aria-label="Commands">
        {#each filtered as command, index (command.id)}
          <li
            id="cmd-{command.id}"
            role="option"
            aria-selected={index === active}
            aria-disabled={command.disabled ? "true" : undefined}
            class={index === active ? "active" : undefined}
            onpointermove={() => (active = index)}
            onclick={() => void execute(command)}
            onkeydown={() => undefined}
          >
            <span>{command.label}</span>
            {#if command.disabled}<span class="hint">
                {command.disabled}
              </span>{:else if command.hint}<span class="hint">{command.hint}</span>{/if}
          </li>
        {/each}
        {#if filtered.length === 0}<li class="none" role="option" aria-selected="false">
            No command matches.
          </li>{/if}
      </ul>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  :global(.mirno-overlay) {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgb(0 0 0 / 0.3);
  }
  :global(.palette) {
    position: fixed;
    z-index: 61;
    top: 12vh;
    left: 50%;
    width: min(560px, calc(100vw - 32px));
    transform: translateX(-50%);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
    box-shadow: var(--mirno-shadow-float);
    overflow: hidden;
  }
  .q {
    width: 100%;
    min-height: 40px;
    padding: 0 16px;
    border: 0;
    border-bottom: 1px solid var(--mirno-rule);
    background: none;
    color: var(--mirno-ink);
    font-size: var(--mirno-text-chat);
    outline: none;
  }
  ul {
    margin: 0;
    padding: 4px;
    list-style: none;
    max-height: 340px;
    overflow: auto;
  }
  li {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    min-height: 28px;
    align-items: center;
    padding: 0 12px;
    border-radius: var(--mirno-radius-control);
    cursor: default;
  }
  li.active {
    background: var(--mirno-selected);
  }
  li[aria-disabled="true"] span:first-child {
    color: var(--mirno-muted);
  }
  .hint {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-family: var(--mirno-font-mono);
  }
  .none {
    color: var(--mirno-muted);
  }
</style>
