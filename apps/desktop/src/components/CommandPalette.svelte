<script lang="ts">
  import { Dialog } from "bits-ui";
  import ModalDialog from "./ModalDialog.svelte";
  import { nextIndex } from "@mirno/views";
  import { useApp, useUi } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { paletteTargets } from "../lib/commands/targets";

  const app = useApp();
  const ui = useUi();
  const commands = useCommands();

  interface Entry {
    id: string;
    label: string;
    hint?: string | undefined;
    disabled?: string | undefined;
    run: () => void | Promise<void>;
  }

  let query = $state("");
  let active = $state(0);

  const entries = $derived<Entry[]>([
    ...commands.palette.map((command) => ({
      id: command.name,
      label: command.label,
      hint: command.shortcutLabel ?? undefined,
      disabled: command.disabled,
      run: () => command.run(),
    })),
    ...paletteTargets(app),
  ]);

  const filtered = $derived.by(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    return entries.filter((c) => words.every((w) => c.label.toLowerCase().includes(w)));
  });

  $effect(() => {
    void query;
    active = 0;
  });

  $effect(() => {
    if (!ui.paletteOpen) return;
    query = "";
    active = 0;
  });

  async function execute(command: Entry | undefined): Promise<void> {
    if (!command || command.disabled) return;
    ui.paletteOpen = false;
    await command.run();
  }

  function onKey(event: KeyboardEvent): void {
    const moved =
      event.key === "ArrowDown" || event.key === "ArrowUp"
        ? nextIndex(active, event.key, { count: filtered.length, axis: "vertical" })
        : null;
    if (moved !== null) {
      event.preventDefault();
      active = moved;
    } else if (event.key === "Enter") {
      event.preventDefault();
      void execute(filtered[active]);
    }
  }
</script>

<ModalDialog bind:open={ui.paletteOpen} class="palette" label="Command palette">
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
</ModalDialog>

<style>
  :global(.palette) {
    --modal-width: 560px;
    --modal-top: 12vh;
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
  /* The field fills the top of the palette, so a line under it says where the keyboard is. */
  .q:focus-visible {
    box-shadow: inset 0 calc(-1 * var(--mirno-ring)) var(--mirno-focus);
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
    min-height: var(--mirno-row-height);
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
