import type { Connection, ShortcutName } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { defaults } from "@mirno/contracts";
import { lumenConnections } from "../testing/lumen";
import { isMac, parseShortcut, shortcut } from "../shortcuts";
import { buildCommands, editorKeys, handleWindowKey, type CommandContext } from "./commands";
import type { QueryTab } from "../state/tabs.svelte";

const connection: Connection = lumenConnections()[0]!;

function fake(overrides: Partial<CommandContext> = {}, tab: Partial<QueryTab> | null = {}) {
  const calls: string[] = [];
  const note =
    (name: string) =>
    (...args: unknown[]) => {
      calls.push([name, ...args.map(String)].join(" "));
    };
  const context: CommandContext = {
    activeQuery: tab ? ({ busy: false, ...tab } as QueryTab) : null,
    connectionName: () => connection.name,
    runBlockReason: () => null,
    hasTab: tab !== null,
    run: () => note("run")(),
    cancel: note("cancel"),
    proposeChange: () => note("propose")(),
    newTab: note("newTab"),
    closeTab: note("closeTab"),
    hasClosedTab: false,
    reopenTab: note("reopenTab"),
    showTabs: note("showTabs"),
    addConnection: note("addConnection"),
    newThread: note("newThread"),
    askAgent: note("askAgent"),
    chooseModel: note("chooseModel"),
    hasProvider: true,
    accessWaits: false,
    answerAccess: note("answerAccess"),
    hideTabs: note("hideTabs"),
    attachActiveTab: note("attach"),
    togglePane: note("toggle"),
    togglePalette: note("palette"),
    showRailView: note("rail"),
    openSettings: note("settings"),
    checkForUpdate: note("check"),
    hasReleases: true,
    closeOverlay: () => false,
    modalOpen: () => false,
    ...overrides,
  };
  return { context, calls };
}

type Press = KeyboardEvent & { prevented: boolean };

/** A key event that records whether the page was told to leave it alone. */
function press(key: string, init: { mod?: boolean } = {}): Press {
  const event = {
    key,
    metaKey: Boolean(init.mod) && isMac,
    ctrlKey: Boolean(init.mod) && !isMac,
    shiftKey: false,
    altKey: false,
    defaultPrevented: false,
    prevented: false,
    preventDefault() {
      this.defaultPrevented = true;
      this.prevented = true;
    },
  };
  return event as unknown as Press;
}

/** The key event of a shortcut from the settings. */
function pressShortcut(name: ShortcutName): Press {
  const { key, mod } = parseShortcut(shortcut(name));
  return press(key, { mod });
}

describe("the command list", () => {
  it("has a shortcut for every shortcut in the settings, and no other", () => {
    const { context } = fake();
    const named = Object.values(buildCommands(context))
      .map((c) => c.shortcut)
      .filter(Boolean)
      .sort();
    expect(named).toEqual(Object.keys(defaults.shortcuts).sort());
  });

  it("names the target of a run, and the reason when there is no tab", () => {
    const withTab = buildCommands(fake().context);
    expect(withTab.runStatement.label).toBe(`Run statement on ${connection.name}`);
    expect(withTab.runStatement.disabled).toBeUndefined();
    const without = buildCommands(fake({}, null).context);
    expect(without.runStatement.label).toBe("Run statement");
    expect(without.runStatement.disabled).toBe("Open a SQL tab first.");
    expect(without.attachSelection.disabled).toBe("Open a SQL tab first.");
  });

  it("carries the reason a run is blocked", () => {
    const commands = buildCommands(
      fake({ runBlockReason: () => "Production is disconnected." }).context,
    );
    expect(commands.runStatement.disabled).toBe("Production is disconnected.");
  });

  it("proposes only a statement that would change something, and never runs it", async () => {
    expect(buildCommands(fake().context).proposeChange.disabled).toMatch(
      /no change of rows at the cursor/,
    );
    expect(buildCommands(fake({}, null).context).proposeChange.disabled).toMatch(/SQL tab/);
    const { context, calls } = fake({}, { writeAtCaret: "UPDATE a SET b = 1" });
    const command = buildCommands(context).proposeChange;
    expect(command.disabled).toBeUndefined();
    expect(command.shortcut).toBeNull();
    await command.run();
    expect(calls).toEqual(["propose"]);
  });

  it("opens a tab with its key, and closes only when one is open", async () => {
    const { context, calls } = fake();
    expect(handleWindowKey(buildCommands(context), pressShortcut("newTab"))).toBe(true);
    expect(handleWindowKey(buildCommands(context), pressShortcut("closeTab"))).toBe(true);
    expect(calls).toEqual(["newTab", "closeTab"]);
    const none = fake({}, null);
    const event = pressShortcut("closeTab");
    expect(buildCommands(none.context).closeTab.disabled).toBe("No tab is open.");
    expect(handleWindowKey(buildCommands(none.context), event)).toBe(true);
    expect(event.defaultPrevented).toBe(true);
    expect(none.calls).toEqual([]);
  });

  it("lets a person choose a model where there is a program to ask", async () => {
    const { context, calls } = fake();
    const command = buildCommands(context).chooseModel;
    expect(command.shortcut).toBe("chooseModel");
    await command.run();
    expect(calls).toEqual(["chooseModel"]);
    const without = buildCommands(fake({ hasProvider: false }).context);
    expect(without.chooseModel.disabled).toBe("No provider is set up.");
  });

  it("goes to a request for access only while one waits", async () => {
    const waiting = fake({ accessWaits: true });
    await buildCommands(waiting.context).answerAccess.run();
    expect(waiting.calls).toEqual(["answerAccess"]);
    expect(buildCommands(fake().context).answerAccess.disabled).toBe(
      "Nobody is asking for access.",
    );
  });

  it("can stop only what runs", () => {
    expect(buildCommands(fake().context).cancelQuery.disabled).toBe("Nothing is running.");
    expect(buildCommands(fake({}, { busy: true }).context).cancelQuery.disabled).toBeUndefined();
  });

  it("leaves the palette itself out of the palette", () => {
    const names = Object.values(buildCommands(fake().context))
      .filter((c) => c.inPalette)
      .map((c) => c.name);
    expect(names).not.toContain("commandPalette");
    expect(names).toContain("newThread");
  });
});

describe("window shortcuts", () => {
  it("runs the command whose shortcut is pressed and takes the key", () => {
    const { context, calls } = fake();
    const event = pressShortcut("newThread");
    expect(handleWindowKey(buildCommands(context), event)).toBe(true);
    expect(calls).toEqual(["newThread"]);
    expect(event.defaultPrevented).toBe(true);
  });

  it("ignores keys no command owns", () => {
    const { context, calls } = fake();
    expect(handleWindowKey(buildCommands(context), press("q", { mod: true }))).toBe(false);
    expect(calls).toEqual([]);
  });

  it("takes the key of a disabled command without running it", () => {
    const { context, calls } = fake({}, null);
    const event = pressShortcut("attachSelection");
    expect(handleWindowKey(buildCommands(context), event)).toBe(true);
    expect(event.defaultPrevented).toBe(true);
    expect(calls).toEqual([]);
  });

  describe("Escape", () => {
    it("closes a pane shown over the work first", () => {
      const { context, calls } = fake({ closeOverlay: () => true }, { busy: true });
      expect(handleWindowKey(buildCommands(context), pressShortcut("cancelQuery"))).toBe(true);
      expect(calls).toEqual([]);
    });

    it("leaves the key to an open dialog or menu", () => {
      const { context, calls } = fake({ modalOpen: () => true }, { busy: true });
      const event = pressShortcut("cancelQuery");
      expect(handleWindowKey(buildCommands(context), event)).toBe(false);
      expect(event.defaultPrevented).toBe(false);
      expect(calls).toEqual([]);
    });

    it("stops a running query", () => {
      const { context, calls } = fake({}, { busy: true });
      const event = pressShortcut("cancelQuery");
      expect(handleWindowKey(buildCommands(context), event)).toBe(true);
      expect(event.defaultPrevented).toBe(true);
      expect(calls).toEqual(["cancel [object Object]"]);
    });

    it("does nothing when nothing runs, and when something else took the key", () => {
      const { context, calls } = fake();
      expect(handleWindowKey(buildCommands(context), pressShortcut("cancelQuery"))).toBe(false);
      const taken = pressShortcut("cancelQuery");
      taken.preventDefault();
      const running = fake({}, { busy: true });
      expect(handleWindowKey(buildCommands(running.context), taken)).toBe(false);
      expect(calls).toEqual([]);
      expect(running.calls).toEqual([]);
    });
  });
});

describe("editor keys", () => {
  it("lists the run commands with the keys from the settings", () => {
    const { context } = fake();
    const keys = editorKeys(() => buildCommands(context));
    expect(keys.map((k) => k.key)).toEqual([defaults.shortcuts.runStatement]);
  });

  it("runs on the tab in front when the key is pressed, not the one it was built for", async () => {
    const first = fake({}, { busy: false });
    const second = fake({}, { busy: false });
    let current = buildCommands(first.context);
    const keys = editorKeys(() => current);
    current = buildCommands(second.context);
    const statement = keys.find((k) => k.key === defaults.shortcuts.runStatement)!;
    await statement.run();
    expect(first.calls).toEqual([]);
    expect(second.calls).toEqual(["run"]);
  });

  it("still runs a blocked command, so that the person is told why it did not start", async () => {
    const run = vi.fn();
    const { context } = fake({ run, runBlockReason: () => "Disconnected." });
    const commands = buildCommands(context);
    expect(commands.runStatement.disabled).toBe("Disconnected.");
    expect(commands.runStatement.reportsWhenBlocked).toBe(true);
    await editorKeys(() => commands)[0]!.run();
    expect(run).toHaveBeenCalled();
  });
});
