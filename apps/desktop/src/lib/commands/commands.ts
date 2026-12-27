import type { ShortcutName } from "@mirno/contracts";
import { matchesShortcut, shortcut, shortcutLabel } from "../shortcuts";
import { NO_CHANGE_AT_CARET } from "../statements";
import type { QueryTab } from "../state/tabs.svelte";
import type { RailView, SettingsSection } from "../state/ui.svelte";

export type CommandName =
  | "commandPalette"
  | "runStatement"
  | "cancelQuery"
  | "proposeChange"
  | "addConnection"
  | "newTab"
  | "closeTab"
  | "reopenTab"
  | "showTabs"
  | "newThread"
  | "askAgent"
  | "hideTabs"
  | "attachSelection"
  | "toggleRail"
  | "toggleAgent"
  | "chooseModel"
  | "answerAccess"
  | "showExplorer"
  | "showThreads"
  | "showSaved"
  | "showChanges"
  | "openSettings"
  | "openShortcuts"
  | "openPrograms"
  | "openProviderSetup"
  | "checkForUpdate"
  | "reportProblem";

/** Where the key of a command is listened for. */
export type KeyScope = "window" | "editor";

export interface Command {
  readonly name: CommandName;
  readonly label: string;
  readonly shortcut: ShortcutName | null;
  /** The shortcut as the person's platform writes it, or null. */
  readonly shortcutLabel: string | null;
  readonly keyScope: KeyScope | null;
  readonly inPalette: boolean;
  /** Why it cannot run now, in words for the person, or undefined when it can. */
  readonly disabled: string | undefined;
  /**
   * Pressing the key of a disabled command still runs it, because running it is what tells the
   * person why it did not start.
   */
  readonly reportsWhenBlocked: boolean;
  run(): void | Promise<void>;
  /**
   * For a key that means something else in some situations. Returns whether the key was used, and
   * calls `preventDefault` itself when it was.
   */
  onKey?(event: KeyboardEvent): boolean;
}

/** What the commands need from the window. The window fills it in once. */
export interface CommandContext {
  readonly activeQuery: QueryTab | null;
  /** Whether any tab is open, of any kind. */
  readonly hasTab: boolean;
  connectionName(tab: QueryTab): string;
  runBlockReason(tab: QueryTab): string | null;
  run(tab: QueryTab): void | Promise<void>;
  cancel(tab: QueryTab): void | Promise<void>;
  /** Keeps the statement as a draft. Nothing runs. */
  proposeChange(tab: QueryTab): void | Promise<void>;
  newTab(): void | Promise<void>;
  /** Closes the tab in front, once it agrees. */
  closeTab(): void | Promise<void>;
  /** Whether a closed tab can be opened again. */
  readonly hasClosedTab: boolean;
  reopenTab(): void | Promise<void>;
  /** Opens the list of all open tabs. */
  showTabs(): void;
  addConnection(): void | Promise<void>;
  newThread(): void | Promise<void>;
  /** Shows the agent pane, with the caret in its field. */
  askAgent(): void;
  /** Whether there is a program that could answer. */
  readonly hasProvider: boolean;
  /** Opens the list of agents and models. */
  chooseModel(): void;
  /** Whether an agent or a program waits for an answer on access. */
  readonly accessWaits: boolean;
  /** Goes to that question, wherever it is. */
  answerAccess(): void | Promise<void>;
  /** Puts the open tabs aside, so the conversation has the window. */
  hideTabs(): void;
  attachActiveTab(): void;
  togglePane(which: "rail" | "agent"): void;
  togglePalette(): void;
  showRailView(view: RailView): void;
  openSettings(section?: SettingsSection): void;
  checkForUpdate(): void | Promise<void>;
  /** Whether there is a public place to look for one. */
  readonly hasReleases: boolean;
  /** Closes a pane shown over the work. Returns whether one was open. */
  closeOverlay(): boolean;
  /** A dialog, menu or list is open and owns the Escape key. */
  modalOpen(): boolean;
}

const NO_TAB = "Open a SQL tab first.";

type Definition = Pick<Command, "label" | "run"> &
  Partial<
    Pick<
      Command,
      "shortcut" | "keyScope" | "inPalette" | "disabled" | "reportsWhenBlocked" | "onKey"
    >
  >;

function define(name: CommandName, definition: Definition): Command {
  const key = definition.shortcut ?? null;
  return {
    name,
    shortcut: key,
    shortcutLabel: key ? shortcutLabel(key) : null,
    keyScope: key ? (definition.keyScope ?? "window") : null,
    inPalette: true,
    disabled: undefined,
    reportsWhenBlocked: false,
    ...definition,
  };
}

/**
 * Every command the window has, with its shortcut, whether it can run now (or why not) and what it
 * does. The palette, buttons, menus, the window's key handler and the editor's keymap all read this
 * one list, so a command is described once.
 */
export function buildCommands(ctx: CommandContext): Record<CommandName, Command> {
  const tab = ctx.activeQuery;
  const blocked = tab ? (ctx.runBlockReason(tab) ?? undefined) : NO_TAB;
  return {
    commandPalette: define("commandPalette", {
      label: "Open the command palette",
      shortcut: "commandPalette",
      inPalette: false,
      run: () => ctx.togglePalette(),
    }),
    runStatement: define("runStatement", {
      label: tab ? `Run statement on ${ctx.connectionName(tab)}` : "Run statement",
      shortcut: "runStatement",
      keyScope: "editor",
      disabled: blocked,
      reportsWhenBlocked: true,
      run: () => {
        if (tab) return ctx.run(tab);
      },
    }),
    cancelQuery: define("cancelQuery", {
      label: "Stop the running query",
      shortcut: "cancelQuery",
      disabled: tab?.busy ? undefined : "Nothing is running.",
      run: () => {
        if (tab) return ctx.cancel(tab);
      },
      onKey: (event) => {
        if (event.defaultPrevented) return false;
        if (ctx.closeOverlay()) return true;
        if (ctx.modalOpen()) return false;
        if (!tab?.busy) return false;
        event.preventDefault();
        void ctx.cancel(tab);
        return true;
      },
    }),
    proposeChange: define("proposeChange", {
      label: "Review this change",
      disabled: tab ? (tab.writeAtCaret ? undefined : NO_CHANGE_AT_CARET) : NO_TAB,
      run: () => {
        if (tab) return ctx.proposeChange(tab);
      },
    }),
    addConnection: define("addConnection", {
      label: "Add a connection",
      run: () => ctx.addConnection(),
    }),
    newTab: define("newTab", {
      label: "New SQL tab",
      shortcut: "newTab",
      run: () => ctx.newTab(),
    }),
    closeTab: define("closeTab", {
      label: "Close this tab",
      shortcut: "closeTab",
      disabled: ctx.hasTab ? undefined : "No tab is open.",
      run: () => ctx.closeTab(),
    }),
    reopenTab: define("reopenTab", {
      label: "Reopen closed tab",
      shortcut: "reopenTab",
      disabled: ctx.hasClosedTab ? undefined : "No tab was closed.",
      run: () => ctx.reopenTab(),
    }),
    showTabs: define("showTabs", {
      label: "Show open tabs",
      disabled: ctx.hasTab ? undefined : "No tab is open.",
      run: () => ctx.showTabs(),
    }),
    newThread: define("newThread", {
      label: "New thread",
      shortcut: "newThread",
      run: () => ctx.newThread(),
    }),
    askAgent: define("askAgent", { label: "Ask the agent", run: () => ctx.askAgent() }),
    chooseModel: define("chooseModel", {
      label: "Choose the agent and model",
      shortcut: "chooseModel",
      disabled: ctx.hasProvider ? undefined : "No provider is set up.",
      run: () => ctx.chooseModel(),
    }),
    answerAccess: define("answerAccess", {
      label: "Answer the request for access",
      shortcut: "answerAccess",
      disabled: ctx.accessWaits ? undefined : "Nobody is asking for access.",
      run: () => ctx.answerAccess(),
    }),
    hideTabs: define("hideTabs", {
      label: "Show only the conversation",
      disabled: ctx.hasTab ? undefined : "The conversation has the window already.",
      run: () => ctx.hideTabs(),
    }),
    attachSelection: define("attachSelection", {
      label: "Attach this tab to the message",
      shortcut: "attachSelection",
      disabled: tab ? undefined : NO_TAB,
      run: () => ctx.attachActiveTab(),
    }),
    toggleRail: define("toggleRail", {
      label: "Toggle project pane",
      shortcut: "toggleRail",
      run: () => ctx.togglePane("rail"),
    }),
    toggleAgent: define("toggleAgent", {
      label: "Toggle agent pane",
      shortcut: "toggleAgent",
      run: () => ctx.togglePane("agent"),
    }),
    showExplorer: define("showExplorer", {
      label: "Show Explorer",
      run: () => ctx.showRailView("explorer"),
    }),
    showThreads: define("showThreads", {
      label: "Show Threads",
      run: () => ctx.showRailView("threads"),
    }),
    showSaved: define("showSaved", {
      label: "Show Saved",
      run: () => ctx.showRailView("saved"),
    }),
    showChanges: define("showChanges", {
      label: "Show Changes",
      run: () => ctx.showRailView("changes"),
    }),
    openSettings: define("openSettings", { label: "Open Settings", run: () => ctx.openSettings() }),
    openShortcuts: define("openShortcuts", {
      label: "Show keyboard shortcuts",
      run: () => ctx.openSettings("shortcuts"),
    }),
    openProviderSetup: define("openProviderSetup", {
      label: "Open provider setup",
      run: () => ctx.openSettings("providers"),
    }),
    openPrograms: define("openPrograms", {
      label: "Pair a program",
      run: () => ctx.openSettings("programs"),
    }),
    checkForUpdate: define("checkForUpdate", {
      label: "Check for updates",
      inPalette: ctx.hasReleases,
      run: () => {
        ctx.openSettings("help");
        return ctx.checkForUpdate();
      },
    }),
    reportProblem: define("reportProblem", {
      label: "Report a problem",
      run: () => ctx.openSettings("help"),
    }),
  };
}

/**
 * The one handler for window shortcuts. Returns whether a command used the key. A matching key is
 * always taken, so the page never does something else with it, but a disabled command does not
 * run unless running it is how the person finds out why.
 */
export function handleWindowKey(
  commands: Readonly<Record<CommandName, Command>>,
  event: KeyboardEvent,
): boolean {
  for (const command of Object.values(commands)) {
    if (command.keyScope !== "window" || !command.shortcut) continue;
    if (!matchesShortcut(event, shortcut(command.shortcut))) continue;
    if (command.onKey) return command.onKey(event);
    event.preventDefault();
    if (!command.disabled || command.reportsWhenBlocked) void command.run();
    return true;
  }
  return false;
}

export interface EditorKey {
  key: string;
  run: () => void | Promise<void>;
}

/** The commands the editor listens for, in the form CodeMirror's keymap takes. */
export function editorKeys(read: () => Readonly<Record<CommandName, Command>>): EditorKey[] {
  return Object.values(read())
    .filter((command) => command.keyScope === "editor" && command.shortcut)
    .map((command) => ({
      key: shortcut(command.shortcut!),
      // Looked up when the key is pressed, so it acts on the tab in front then.
      run: () => read()[command.name].run(),
    }));
}
