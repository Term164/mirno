import { getContext, setContext } from "svelte";
import {
  buildCommands,
  editorKeys,
  handleWindowKey,
  type Command,
  type CommandContext,
  type CommandName,
  type EditorKey,
} from "./commands";

/** The window's commands, kept up to date as the window changes. */
export class Commands {
  readonly #all = $derived.by(() => buildCommands(this.#context));
  readonly #context: CommandContext;

  constructor(context: CommandContext) {
    this.#context = context;
  }

  get(name: CommandName): Command {
    return this.#all[name];
  }

  get all(): Command[] {
    return Object.values(this.#all);
  }

  /** In the order they are listed in the palette. */
  get palette(): Command[] {
    return Object.values(this.#all).filter((command) => command.inPalette);
  }

  handleKey(event: KeyboardEvent): boolean {
    return handleWindowKey(this.#all, event);
  }

  get editorKeys(): EditorKey[] {
    return editorKeys(() => this.#all);
  }
}

const KEY = Symbol("mirno.commands");

export function provideCommands(commands: Commands): void {
  setContext(KEY, commands);
}

export function useCommands(): Commands {
  const commands = getContext<Commands | undefined>(KEY);
  if (!commands) throw new Error("The commands are not available here.");
  return commands;
}
