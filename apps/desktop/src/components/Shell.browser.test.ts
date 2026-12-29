import { MirnoClient, defaults, type Provider } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { defaultLayout } from "../lib/layout";
import { prefs } from "../lib/prefs.svelte";
import { fixture, type FixtureName } from "../lib/testing/fixtures";
import {
  createMemoryTransport,
  type MemoryOptions,
  type MemorySeed,
} from "../lib/testing/memory-transport";

const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? "Meta" : "Control";

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout({ ...defaultLayout(), agentOpen: false });
});

afterEach(() => {
  prefs.setLayout(defaultLayout());
});

async function mountWindow(
  name: FixtureName = "fresh",
  change: (seed: MemorySeed) => void = () => undefined,
  options: Partial<MemoryOptions> = {},
) {
  const { seed, open } = fixture(name);
  change(seed);
  const transport = createMemoryTransport(seed, { agentDelayMs: 0, ...options });
  const screen = render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial: open,
  });
  return Object.assign(await screen, { service: transport.service });
}

/** The conversation while it has the window. */
const conversation = (screen: Awaited<ReturnType<typeof mountWindow>>) =>
  screen.getByRole("main", { name: "Agent" });

describe("the conversation beside the tabs", () => {
  it("is never wider than its pane, however much the agent did", async () => {
    prefs.setLayout({ ...defaultLayout(), agentOpen: true });
    const screen = await mountWindow("investigation", (seed) => {
      for (const message of Object.values(seed.messages ?? {}).flat())
        message.parts = message.parts.map((part) =>
          part.kind === "tool"
            ? {
                ...part,
                activity: { ...part.activity, summary: "Looked at one more table. ".repeat(12) },
              }
            : part,
        );
    });
    const log = screen.getByRole("log", { name: "Conversation" });
    await expect.element(log.getByRole("button", { name: /^Looked at/ })).toBeVisible();
    expect(log.element().scrollWidth).toBe(log.element().clientWidth);
  });
});

describe("the conversation", () => {
  const question = "Show weekly signups by country for the last eight complete weeks.";

  async function answered() {
    const screen = await mountWindow();
    const main = conversation(screen);
    await userEvent.fill(main.getByRole("textbox", { name: "Message the agent" }), question);
    await main.getByRole("button", { name: "Send" }).click();
    const card = screen.getByRole("region", { name: /^Result: / });
    await expect.element(card).toBeVisible();
    return { screen, card };
  }

  it("has the window at the start, and New thread puts the caret in its field", async () => {
    const screen = await mountWindow();
    await expect.element(conversation(screen)).toBeVisible();
    await expect.element(screen.getByRole("main", { name: "Workspace" })).not.toBeInTheDocument();
    await screen
      .getByRole("complementary", { name: "Project" })
      .getByRole("button", { name: /New thread/ })
      .click();
    await expect
      .element(conversation(screen).getByRole("textbox", { name: "Message the agent" }))
      .toHaveFocus();
  });

  it("shows an answer in its place, and Open puts the data beside it", async () => {
    const { screen, card } = await answered();
    await expect.element(card.getByText("Local", { exact: true })).toBeVisible();
    await expect.element(card.getByText(/^\d+ rows$/)).toBeVisible();
    const chart = card.getByRole("img", { name: /Highest .+ Lowest / });
    await expect.element(chart).toBeVisible();
    // The drawing comes later, and must leave the summary in place.
    await expect.poll(() => chart.element().querySelector("svg")).not.toBeNull();
    await expect.element(chart).toBeVisible();
    await expect.element(conversation(screen)).toBeVisible();

    await card.getByRole("button", { name: /^Open/ }).click();
    await expect.element(screen.getByRole("main", { name: "Workspace" })).toBeVisible();
    await expect.element(screen.getByRole("complementary", { name: "Agent" })).toBeVisible();
    await expect.element(card.getByText("Open beside this conversation.")).toBeVisible();
    await expect.element(screen.getByRole("button", { name: "Edit SQL" })).toBeVisible();
  });

  it("says where an answer came from when asked, and when its SQL was edited", async () => {
    const { screen, card } = await answered();
    await card.getByRole("button", { name: /^Open/ }).click();
    await expect.element(screen.getByText("SQL edited since")).not.toBeInTheDocument();
    await screen.getByRole("button", { name: "Edit SQL" }).click();
    await userEvent.keyboard("-- mine ");
    await expect.element(screen.getByText("SQL edited since")).toBeVisible();
    await screen.getByRole("button", { name: "Details" }).click();
    const details = page.getByRole("dialog", { name: "Where this result came from" });
    await expect.element(details.getByText(/UTC$/).first()).toBeVisible();
    await expect.element(details.getByText("Local", { exact: true })).toBeVisible();
    await details.getByRole("button", { name: "Load this SQL into the editor" }).click();
    await expect.element(screen.getByText("SQL edited since")).not.toBeInTheDocument();
  });

  it("keeps what is typed when the tabs come and go", async () => {
    const { screen, card } = await answered();
    const field = screen.getByRole("textbox", { name: "Message the agent" });
    await userEvent.fill(field, "And by plan?");
    await card.getByRole("button", { name: /^Open/ }).click();
    await expect.element(field).toHaveValue("And by plan?");
    await screen.getByRole("button", { name: "Show only the conversation" }).click();
    await expect.element(conversation(screen)).toBeVisible();
    await expect.element(field).toHaveValue("And by plan?");
    await conversation(screen)
      .getByRole("button", { name: /^Tabs · 1/ })
      .click();
    await expect.element(screen.getByRole("main", { name: "Workspace" })).toBeVisible();
  });

  it("gives way to tables and SQL when no agent is ready", async () => {
    const screen = await mountWindow("fresh", (seed) => {
      seed.providers = seed.providers.map((provider) => ({
        ...provider,
        status: { kind: "notInstalled" },
      }));
    });
    const work = screen.getByRole("main", { name: "Workspace" });
    await expect.element(work.getByRole("heading", { name: "Set up an agent" })).toBeVisible();
    await expect.element(work.getByRole("button", { name: "New SQL tab" })).toBeVisible();
    await expect
      .element(screen.getByRole("tab", { name: "Explorer" }))
      .toHaveAttribute("aria-selected", "true");
  });
});

describe("setting up an agent", () => {
  const { claudeCode, codex } = defaults.agents;
  const withStatus = (status: Provider["status"], provider: Provider): Provider => ({
    ...provider,
    status,
  });
  const start = (statusOf: (provider: Provider) => Provider["status"]) =>
    mountWindow("fresh", (seed) => {
      seed.providers = seed.providers.map((p) => withStatus(statusOf(p), p));
    });

  afterEach(() => prefs.setProvider(null, null));

  it("shows how to install one, and the conversation once one is ready", async () => {
    const screen = await start(() => ({ kind: "notInstalled" }));
    const agents = screen.getByRole("list", { name: "Agents" });
    await expect.element(agents.getByText(claudeCode.setup.install)).toBeVisible();
    await expect.element(agents.getByText(codex.setup.install)).toBeVisible();
    await expect.element(agents.getByText(claudeCode.setup.account)).toBeVisible();

    // Installed in a terminal, and the person comes back.
    const answer = (status: Provider["status"]) => {
      screen.service.providers = screen.service.providers.map((p) =>
        p.id === claudeCode.id ? withStatus(status, p) : p,
      );
      window.dispatchEvent(new Event("focus"));
    };
    answer({ kind: "notAuthenticated", version: "2.1.356" });
    await expect.element(agents.getByText(/claude auth login$/)).toBeVisible();
    await expect.element(agents.getByText(claudeCode.setup.install)).not.toBeInTheDocument();
    answer({ kind: "ready", version: "2.1.356" });
    await expect
      .element(conversation(screen).getByRole("textbox", { name: "Message the agent" }))
      .toHaveFocus();
  });

  it("offers one that is ready when the chosen one is not", async () => {
    prefs.setProvider(codex.id, null);
    const screen = await start((p) =>
      p.id === claudeCode.id ? { kind: "ready", version: "2.1.356" } : { kind: "notInstalled" },
    );
    await screen.getByRole("button", { name: "Use Claude Code" }).click();
    await expect.element(conversation(screen)).toBeVisible();
    expect(prefs.provider).toBe(claudeCode.id);
  });
});

describe("closing a tab from the tab strip", () => {
  it("moves the focus to the tab in front", async () => {
    const screen = await mountWindow();
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await screen.getByRole("button", { name: "New SQL tab" }).first().click();
    await expect.element(strip).toBeVisible();
    await screen.getByRole("button", { name: "New SQL tab" }).last().click();
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(2);
    const front = () => strip.element().querySelector<HTMLElement>('[aria-selected="true"]')!;
    front().focus();
    await userEvent.keyboard("{Delete}");
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(1);
    await expect.poll(() => document.activeElement).toBe(front());
  });

  it("moves the focus to the question field when it was the last tab", async () => {
    const screen = await mountWindow();
    await conversation(screen).getByRole("button", { name: "New SQL tab" }).click();
    const tab = screen.getByRole("tablist", { name: "Open tabs" }).getByRole("tab");
    await expect.element(tab).toBeVisible();
    tab.element().focus();
    await userEvent.keyboard("{Delete}");
    await expect
      .element(conversation(screen).getByRole("textbox", { name: "Message the agent" }))
      .toHaveFocus();
  });
});

describe("renaming a tab in the tab strip", () => {
  async function openTab() {
    const screen = await mountWindow();
    await screen.getByRole("button", { name: "New SQL tab" }).first().click();
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(1);
    const tab = strip.getByRole("tab");
    const before = tab.element().querySelector(".text")!.textContent;
    await tab.dblClick();
    const field = screen.getByRole("textbox", { name: "Tab name" });
    await expect.element(field).toHaveFocus();
    return { screen, strip, field, before };
  }

  it("leaves the name as it was after Escape", async () => {
    const { strip, field, before } = await openTab();
    await userEvent.fill(field, "Discarded name");
    await userEvent.keyboard("{Escape}");
    await expect.element(strip.getByRole("tab")).toBeVisible();
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(strip.getByRole("tab").element().querySelector(".text")!.textContent).toBe(before);
  });

  it("saves the name after Enter", async () => {
    const { strip, field } = await openTab();
    await userEvent.fill(field, "Kept name");
    await userEvent.keyboard("{Enter}");
    await expect.element(strip.getByRole("tab", { name: /Kept name/ })).toBeVisible();
  });
});

describe("moving between tabs with the keyboard", () => {
  it("moves the focus and the selection with the arrow keys and wraps", async () => {
    const screen = await mountWindow();
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await screen.getByRole("button", { name: "New SQL tab" }).first().click();
    await screen.getByRole("button", { name: "New SQL tab" }).last().click();
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(2);
    const tabs = () => strip.getByRole("tab").elements() as HTMLElement[];
    tabs()[1]?.focus();
    await userEvent.keyboard("{ArrowRight}");
    await expect.poll(() => document.activeElement).toBe(tabs()[0]);
    expect(tabs()[0]?.getAttribute("aria-selected")).toBe("true");
    await userEvent.keyboard("{End}");
    await expect.poll(() => document.activeElement).toBe(tabs()[1]);
  });

  it("keeps the close buttons out of the tab list", async () => {
    const screen = await mountWindow();
    await screen.getByRole("button", { name: "New SQL tab" }).first().click();
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(1);
    const list = strip.element();
    const exposed = [...list.querySelectorAll("button")].filter(
      (button) =>
        button.getAttribute("role") !== "tab" &&
        !button.closest("[aria-hidden='true']") &&
        button.getAttribute("aria-hidden") !== "true",
    );
    expect(exposed).toEqual([]);
  });
});

describe("the settings dialog", () => {
  it("moves between sections with the arrow keys, traps the focus and returns it on Escape", async () => {
    const screen = await mountWindow();
    const opener = screen.getByRole("button", { name: "Settings" });
    await opener.click();
    const dialog = screen.getByRole("dialog");
    await expect.element(dialog).toBeVisible();
    const nav = dialog.getByRole("navigation", { name: "Settings sections" });
    const buttons = () => nav.element().querySelectorAll("button");
    buttons()[0]?.focus();
    await userEvent.keyboard("{ArrowDown}");
    await expect.poll(() => document.activeElement).toBe(buttons()[1]);
    expect(buttons()[1]?.getAttribute("aria-current")).toBe("page");
    for (let i = 0; i < 40; i += 1) await userEvent.keyboard("{Tab}");
    expect(dialog.element().contains(document.activeElement)).toBe(true);
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.poll(() => document.activeElement).toBe(opener.element());
  });
});

describe("the list of changes", () => {
  it("leads back to the receipt of a saved change, and to its revert", async () => {
    const screen = await mountWindow("receipt");
    const rail = screen.getByRole("complementary", { name: "Project" });
    await rail.getByRole("tab", { name: "Changes" }).click();
    await rail.getByRole("button", { name: /Deactivate 3 test accounts.*Saved/ }).click();
    await screen.getByRole("button", { name: "Revert", exact: true }).click();
    await expect
      .element(rail.getByRole("button", { name: /Revert: Deactivate 3 test accounts.*Draft/ }))
      .toBeVisible();
  });

  it("keeps the receipt of a removed connection readable, and only offers what still works", async () => {
    const screen = await mountWindow("receipt");
    const change = fixture("receipt").seed.proposals!.find((p) => p.state.kind === "committed")!;
    screen.service.emit({ kind: "connectionRemoved", connectionId: change.target.connectionId });
    const rail = screen.getByRole("complementary", { name: "Project" });
    await rail.getByRole("tab", { name: "Changes" }).click();
    await rail
      .getByRole("button", { name: /Deactivate 3 test accounts.*Connection removed/ })
      .click();
    await expect.element(screen.getByText("The connection was removed")).toBeVisible();
    await expect.element(screen.getByText(/^Changed 3 rows in /)).toBeVisible();
    await expect.element(screen.getByRole("button", { name: "Delete old values" })).toBeVisible();
    await expect
      .element(screen.getByRole("button", { name: "Revert", exact: true }))
      .not.toBeInTheDocument();
    await expect.element(screen.getByRole("textbox", { name: "SQL of this change" })).toBeVisible();
  });
});

describe("the tab of a change", () => {
  const more = page.getByRole("button", { name: "More for this change" });

  it("shows old and new values first, and the SQL on request", async () => {
    const screen = await mountWindow("preview");
    await expect.element(screen.getByRole("heading", { name: "3 rows in accounts" })).toBeVisible();
    const values = screen.getByRole("list", { name: "Old and new values" });
    await expect.element(values.getByText("active", { exact: true }).first()).toBeVisible();
    await expect.element(values.getByText("inactive", { exact: true }).first()).toBeVisible();
    const sql = screen.getByRole("textbox", { name: "Proposed SQL, not run" });
    await expect.element(sql).not.toBeInTheDocument();
    await screen.getByRole("button", { name: "Proposed SQL" }).click();
    await expect.element(sql).toBeVisible();
    await more.click();
    await expect.element(page.getByRole("menuitem", { name: /^Copy to Sandbox/ })).toBeVisible();
  });

  it("shows the warnings of a preview, and every row when asked", async () => {
    const warning = "The change has no condition, so it is for every row of the table.";
    const { rowsListed } = defaults.changeTab;
    const screen = await mountWindow("preview", (seed) => {
      for (const { state } of seed.proposals!) {
        if (state.kind !== "previewed") continue;
        const row = state.plan.rows[0]!;
        state.plan.rows = Array.from({ length: rowsListed + 3 }, (_, at) => ({
          ...row,
          key: row.key.map((k) => ({ ...k, value: { t: "int" as const, v: `${9000 + at}` } })),
        }));
        state.plan.warnings = [warning];
      }
    });
    await expect.element(screen.getByText(warning)).toBeVisible();
    const last = screen.getByText(new RegExp(`${9000 + rowsListed + 2}`));
    await expect.element(last).not.toBeInTheDocument();
    await screen.getByRole("button", { name: "Show 3 rows more" }).click();
    await expect.element(last).toBeVisible();
  });

  it("shows the SQL of a draft, whose old values nobody has read yet", async () => {
    const screen = await mountWindow("preview", (seed) => {
      for (const proposal of seed.proposals!) proposal.state = { kind: "draft" };
    });
    await expect
      .element(screen.getByRole("textbox", { name: "Proposed SQL, not run" }))
      .toBeVisible();
    await expect.element(screen.getByRole("button", { name: "Review change" })).toBeVisible();
  });
});

describe("the project menu", () => {
  it("shows the arrow of Edit a connection, whatever the thread list styles", async () => {
    const screen = await mountWindow();
    await screen.getByRole("button", { name: /Change project/ }).click();
    const item = page.getByRole("menuitem", { name: /Edit a connection/ });
    await expect.element(item).toBeVisible();
    const arrow = item.element().querySelector("svg")!;
    expect(getComputedStyle(arrow).opacity).toBe("1");
  });
});

describe("the Explorer", () => {
  async function openExplorer(name: FixtureName = "fresh") {
    const screen = await mountWindow(name);
    const rail = screen.getByRole("complementary", { name: "Project" });
    await rail.getByRole("tab", { name: "Explorer" }).click();
    const tree = rail.getByRole("tree");
    await expect.element(tree).toBeVisible();
    return { screen, rail, tree };
  }
  const firstTable = (tree: ReturnType<typeof page.getByRole>) =>
    tree.element().querySelector<HTMLElement>('[role="treeitem"][aria-level="2"]')!;

  it("shows the rows of a table with one click, and brings the same tab back on a second", async () => {
    const { screen, tree } = await openExplorer();
    await expect.poll(() => firstTable(tree)).not.toBeNull();
    const name = firstTable(tree).querySelector(".label")!.textContent!;
    firstTable(tree).click();
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(1);
    await expect.poll(() => strip.element().querySelector(".text")?.textContent).toBe(name);
    await expect.element(screen.getByRole("grid")).toBeVisible();
    firstTable(tree).click();
    await expect.element(screen.getByRole("grid")).toBeVisible();
    expect(strip.getByRole("tab").elements().length).toBe(1);
  });

  it("says so when the login sees no tables in a database", async () => {
    const screen = await mountWindow("fresh", (seed) => {
      seed.tables = [];
    });
    const rail = screen.getByRole("complementary", { name: "Project" });
    await rail.getByRole("tab", { name: "Explorer" }).click();
    await expect.element(rail.getByText(/has no tables that this login can see/)).toBeVisible();
  });

  it("opens and closes a table with its arrow and opens nothing else", async () => {
    const { screen, tree } = await openExplorer();
    await expect.poll(() => firstTable(tree)).not.toBeNull();
    const row = firstTable(tree);
    expect(row.getAttribute("aria-expanded")).toBe("false");
    row.querySelector<HTMLElement>(".twisty")!.click();
    await expect.poll(() => firstTable(tree).getAttribute("aria-expanded")).toBe("true");
    await expect
      .poll(() => tree.element().querySelectorAll('[role="treeitem"][aria-level="3"]').length)
      .toBeGreaterThan(0);
    await expect
      .element(screen.getByRole("tablist", { name: "Open tabs" }))
      .not.toBeInTheDocument();
  });

  it("opens the structure of a table from its own button", async () => {
    const { screen, tree } = await openExplorer();
    await expect.poll(() => firstTable(tree)).not.toBeNull();
    const name = firstTable(tree).querySelector(".label")!.textContent!;
    firstTable(tree).querySelector<HTMLElement>("[aria-label^='Structure of']")!.click();
    const definition = screen.getByRole("region", { name: "Definition" });
    await expect.element(definition.getByRole("heading", { name, level: 2 })).toBeVisible();
    await expect.element(definition.getByRole("button", { name: "Show rows" })).toBeVisible();
  });

  it("shows in Structure what points at a table, its checks, and code only when asked", async () => {
    const { screen, tree } = await openExplorer();
    await tree.getByRole("treeitem", { name: /^accounts/ }).hover();
    await tree.getByRole("button", { name: "Structure of accounts" }).click();
    const definition = screen.getByRole("region", { name: "Definition" });
    await expect.element(definition.getByText("Referenced by")).toBeVisible();
    await expect.element(definition.getByText("status IN ('active', 'inactive')")).toBeVisible();
    const list = screen.getByRole("complementary", { name: "What the database holds" });
    await list.getByRole("button", { name: "audited_settings" }).click();
    const code = definition.getByRole("textbox", { name: "Code of audited_settings_changed" });
    await expect.element(definition.getByText("Triggers", { exact: true })).toBeVisible();
    await expect.element(code).not.toBeInTheDocument();
    await definition.getByRole("button", { name: "audited_settings_changed" }).click();
    await expect.element(code).toBeVisible();
    await list.getByRole("button", { name: "signup_comparison" }).click();
    await expect
      .element(definition.getByRole("textbox", { name: "Code of signup_comparison" }))
      .toBeVisible();
  });

  it("draws how a table connects, grows it, and says the same in a list", async () => {
    const { screen, tree } = await openExplorer();
    await tree.getByRole("treeitem", { name: /^events/ }).hover();
    await tree.getByRole("button", { name: "Map of events" }).click();
    await expect
      .element(screen.getByRole("heading", { name: "events and 1 connected table" }))
      .toBeVisible();
    const map = screen.getByRole("group", { name: /^Map of 2 tables with 1 foreign key/ });
    await expect.element(map).toBeVisible();
    await map.getByRole("button", { name: "Add 1 more connected to accounts" }).click();
    await expect
      .element(screen.getByRole("heading", { name: "events and 2 connected tables" }))
      .toBeVisible();
    await screen.getByRole("button", { name: "As a list" }).click();
    await expect
      .element(screen.getByRole("row", { name: "memberships account_id accounts id" }))
      .toBeVisible();
    await screen.getByRole("button", { name: "As a list" }).click();
    await screen.getByRole("button", { name: "Show all tables" }).click();
    await expect.element(screen.getByRole("heading", { name: "All 9 tables" })).toBeVisible();
  });

  describe("the map of all tables", () => {
    async function openMap() {
      const { screen } = await openExplorer();
      await screen.getByRole("button", { name: "Show how the tables of Local connect" }).click();
      await expect.element(heading(screen, "All 9 tables")).toBeVisible();
      return screen;
    }
    type Screen = Awaited<ReturnType<typeof openMap>>;
    const heading = (screen: Screen, name: string) => screen.getByRole("heading", { name });
    const map = (screen: Screen) => screen.getByRole("group", { name: /^Map of/ });
    const table = (screen: Screen, name: string) =>
      map(screen).getByRole("button", { name, exact: true });
    const tables = (screen: Screen) =>
      [...map(screen).element().querySelectorAll(".box")].map((box) =>
        box.getAttribute("aria-label"),
      );

    it("keeps a table and the ones next to it, walks on from there, and goes back", async () => {
      const screen = await openMap();
      await table(screen, "events").click();
      await expect.element(heading(screen, "events and 1 connected table")).toBeVisible();
      expect(tables(screen).sort()).toEqual(["accounts", "events"]);
      await expect.element(table(screen, "events")).toHaveAttribute("aria-pressed", "true");
      await table(screen, "accounts").click();
      await expect.element(heading(screen, "accounts and 2 connected tables")).toBeVisible();
      const back = screen.getByRole("button", { name: "Back", exact: true });
      await back.click();
      await expect.element(heading(screen, "events and 1 connected table")).toBeVisible();
      await back.click();
      await expect.element(heading(screen, "All 9 tables")).toBeVisible();
      await expect.element(back).not.toBeInTheDocument();
    });

    it("takes a click anywhere on a table, and a second one brings all tables back", async () => {
      const screen = await openMap();
      const box = () => map(screen).getByRole("group", { name: "events", exact: true });
      await box().click({ position: { x: 100, y: 60 } });
      await expect.element(heading(screen, "events and 1 connected table")).toBeVisible();
      await box().click({ position: { x: 100, y: 60 } });
      await expect.element(heading(screen, "All 9 tables")).toBeVisible();
      // Two clicks of a double click are one choice.
      await table(screen, "events").dblClick();
      await expect.element(heading(screen, "events and 1 connected table")).toBeVisible();
    });

    it("comes back at the size it had, at the table that was looked at", async () => {
      const screen = await openMap();
      await screen.getByRole("button", { name: "Zoom in" }).click();
      await screen.getByRole("button", { name: "Zoom in" }).click();
      const size = () => screen.getByRole("button", { name: /percent/ }).element().textContent;
      const large = size();
      await table(screen, "events").click();
      await expect.poll(size).not.toBe(large);
      await screen.getByRole("button", { name: "Show all tables" }).click();
      await expect.element(heading(screen, "All 9 tables")).toBeVisible();
      expect(size()).toBe(large);
      await expect.element(table(screen, "events")).toBeInViewport();
    });

    it("keeps the place of the keyboard", async () => {
      const screen = await openMap();
      const focused = () => document.activeElement?.textContent?.trim();
      table(screen, "accounts").element().focus();
      await userEvent.keyboard("{Enter}");
      await expect.element(heading(screen, "accounts and 2 connected tables")).toBeVisible();
      await expect.poll(focused).toBe("accounts");
      // These buttons go away with what they undo.
      for (const name of ["Show all tables", "Back"]) {
        if (name === "Back") {
          await userEvent.keyboard("{Enter}");
          await expect.element(heading(screen, "accounts and 2 connected tables")).toBeVisible();
        }
        screen.getByRole("button", { name, exact: true }).element().focus();
        await userEvent.keyboard("{Enter}");
        await expect.element(heading(screen, "All 9 tables")).toBeVisible();
        await expect.poll(focused).toBe("accounts");
      }
    });

    it("is pulled along by a table too, and that is not a click", async () => {
      const screen = await openMap();
      for (let i = 0; i < 3; i++) await screen.getByRole("button", { name: "Zoom in" }).click();
      const area = map(screen).element();
      area.scrollLeft = 100;
      const from = area.scrollLeft;
      expect(from).toBeGreaterThan(0);
      const name = table(screen, "accounts").element();
      const { left, top } = name.getBoundingClientRect();
      const at = (x: number) => ({
        bubbles: true,
        cancelable: true,
        button: 0,
        pointerId: 1,
        clientX: left + x,
        clientY: top + 5,
      });
      name.dispatchEvent(new PointerEvent("pointerdown", at(40)));
      window.dispatchEvent(new PointerEvent("pointermove", at(80)));
      window.dispatchEvent(new PointerEvent("pointerup", at(80)));
      name.dispatchEvent(new MouseEvent("click", { ...at(80), detail: 1 }));
      expect(area.scrollLeft).toBe(from - 40);
      await expect.element(heading(screen, "All 9 tables")).toBeVisible();
      await table(screen, "accounts").click();
      await expect.element(heading(screen, "accounts and 2 connected tables")).toBeVisible();
    });

    it("leaves a press on its scrollbar to the scrollbar", async () => {
      const screen = await openMap();
      const area = map(screen).element();
      const { left, top } = area.getBoundingClientRect();
      // Only a scrollbar is the area itself. Beside the map there is its floor.
      const beside = document.elementFromPoint(left + 40, top + 40);
      expect(beside !== area && area.contains(beside)).toBe(true);
      for (let i = 0; i < 3; i++) await screen.getByRole("button", { name: "Zoom in" }).click();
      area.scrollLeft = 100;
      const at = (x: number) => ({
        bubbles: true,
        button: 0,
        pointerId: 1,
        clientX: left + x,
        clientY: top + area.clientHeight - 2,
      });
      area.dispatchEvent(new PointerEvent("pointerdown", at(200)));
      window.dispatchEvent(new PointerEvent("pointermove", at(160)));
      window.dispatchEvent(new PointerEvent("pointerup", at(160)));
      expect(area.scrollLeft).toBe(100);
    });

    it("leads from the table to its rows and its structure", async () => {
      const screen = await openMap();
      await expect
        .element(screen.getByRole("button", { name: "Structure" }))
        .not.toBeInTheDocument();
      await table(screen, "events").click();
      const strip = screen.getByRole("tablist", { name: "Open tabs" });
      await screen.getByRole("button", { name: "Show rows" }).click();
      await expect.element(screen.getByRole("grid")).toBeVisible();
      await strip.getByRole("tab", { name: /^Map/ }).click();
      await expect.element(heading(screen, "events and 1 connected table")).toBeVisible();
      await screen.getByRole("button", { name: "Structure", exact: true }).click();
      const definition = screen.getByRole("region", { name: "Definition" });
      await expect
        .element(definition.getByRole("heading", { name: "events", level: 2 }))
        .toBeVisible();
    });
  });

  it("filters the tables by name and says when nothing has that name", async () => {
    const { rail, tree } = await openExplorer();
    await expect.poll(() => firstTable(tree)).not.toBeNull();
    const all = tree.element().querySelectorAll('[aria-level="2"]').length;
    const name = firstTable(tree).querySelector(".label")!.textContent!;
    const field = rail.getByRole("searchbox", { name: "Filter by name" });
    await field.fill(name);
    await expect
      .poll(() => tree.element().querySelectorAll('[aria-level="2"]').length)
      .toBeLessThanOrEqual(all);
    await expect.element(tree.getByText(name, { exact: true }).first()).toBeVisible();
    await field.fill("no such name anywhere");
    await expect
      .element(rail.getByText("Nothing in this database has that in its name."))
      .toBeVisible();
  });
});

describe("keys for tabs", () => {
  it("opens a SQL tab and closes the one in front", async () => {
    const screen = await mountWindow();
    await userEvent.keyboard(`{${mod}>}t{/${mod}}`);
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(1);
    await userEvent.keyboard(`{${mod}>}w{/${mod}}`);
    await expect.element(strip).not.toBeInTheDocument();
  });

  it("lists the shortcuts in Settings", async () => {
    const screen = await mountWindow();
    await screen.getByRole("button", { name: "Settings", exact: true }).click();
    await screen.getByRole("button", { name: "Shortcuts", exact: true }).click();
    await expect.element(screen.getByText("Close this tab")).toBeVisible();
    await expect.element(screen.getByText("Arrow keys move between cells.")).toBeVisible();
  });
});

describe("the list of open tabs", () => {
  const openTabs = async (count: number): Promise<void> => {
    for (let i = 0; i < count; i += 1) await userEvent.keyboard(`{${mod}>}t{/${mod}}`);
  };

  it("names every tab with its target and brings the chosen one to the front", async () => {
    await page.viewport(1024, 768);
    const screen = await mountWindow();
    await openTabs(8);
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(8);
    const first = strip.getByRole("tab").first();
    await expect.element(first).not.toBeInViewport();

    await screen.getByRole("button", { name: /^8 open tabs\. Show the list$/ }).click();
    const menu = screen.getByRole("menu");
    await expect.poll(() => menu.getByRole("menuitem").elements().length).toBe(8);
    await expect
      .poll(() => menu.getByRole("menuitem").last().element().textContent)
      .toContain("In front.");
    await expect
      .poll(() => menu.getByRole("menuitem").first().element().textContent)
      .toContain("Local");
    await menu.getByRole("menuitem").first().click();
    await expect.element(first).toHaveAttribute("aria-selected", "true");
    await expect.element(first).toBeInViewport();
  });

  it("says on its button when a tab out of view has a new result, until it is looked at", async () => {
    await page.viewport(1024, 768);
    const screen = await mountWindow("investigation");
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(1);
    await openTabs(8);
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(9);
    await expect.element(strip.getByRole("tab").first()).not.toBeInViewport();

    const artifact = fixture("investigation").seed.artifacts![0]!;
    const latest = artifact.versions.at(-1)!;
    screen.service.emit({
      kind: "artifact",
      artifact: {
        ...artifact,
        versions: [...artifact.versions, { ...latest, version: latest.version + 1 }],
      },
    });

    const button = screen.getByRole("button", {
      name: "9 open tabs. 1 tab out of view has a new result. Show the list",
    });
    await expect.element(button).toBeVisible();
    await expect.poll(() => button.element().textContent?.trim()).toBe("new");
    await button.click();
    const item = screen.getByRole("menu").getByRole("menuitem").first();
    await expect.poll(() => item.element().textContent).toContain("new");
    await item.click();
    await expect
      .element(screen.getByRole("button", { name: "9 open tabs. Show the list" }))
      .toBeVisible();
  });

  it("opens from the command palette and is used with the keyboard", async () => {
    const screen = await mountWindow();
    await openTabs(3);
    await userEvent.keyboard(`{${mod}>}k{/${mod}}`);
    await userEvent.keyboard("Show open tabs{Enter}");
    const menu = screen.getByRole("menu");
    await expect.element(menu).toBeVisible();
    await userEvent.keyboard("{ArrowDown}{Enter}");
    await expect.element(menu).not.toBeInTheDocument();
    const tabs = screen.getByRole("tablist", { name: "Open tabs" }).getByRole("tab");
    await expect
      .poll(() => tabs.elements().filter((tab) => tab.ariaSelected === "true").length)
      .toBe(1);
  });
});

describe("the command palette", () => {
  it("starts at the first command each time it opens", async () => {
    const screen = await mountWindow();
    const first = screen.getByRole("listbox", { name: "Commands" }).getByRole("option").first();
    await userEvent.keyboard(`{${mod}>}k{/${mod}}`);
    await userEvent.keyboard("{ArrowDown}{ArrowDown}");
    await expect.element(first).toHaveAttribute("aria-selected", "false");
    await userEvent.keyboard("{Escape}");
    await expect.element(first).not.toBeInTheDocument();
    await userEvent.keyboard(`{${mod}>}k{/${mod}}`);
    await expect.element(first).toHaveAttribute("aria-selected", "true");
  });
});

describe("a table from the Explorer", () => {
  async function openAccounts() {
    const screen = await mountWindow();
    await screen.getByRole("tab", { name: "Explorer" }).click();
    const accounts = screen.getByRole("treeitem", { name: /^accounts/ });
    await accounts.dblClick();
    await expect.element(screen.getByRole("grid")).toBeVisible();
    return screen;
  }

  it("opens once on a double click, with its SQL on one line", async () => {
    const screen = await openAccounts();
    const tabs = screen.getByRole("tablist", { name: "Open tabs" }).getByRole("tab");
    expect(tabs.elements().length).toBe(1);
    const sql = screen.getByRole("region", { name: "SQL", exact: true });
    await expect
      .element(sql.getByText('SELECT * FROM "accounts" ORDER BY "id" LIMIT 500'))
      .toBeVisible();
    await expect.element(sql.getByRole("button", { name: /Run on Local/ })).toBeVisible();
    expect(sql.getByRole("textbox").elements()).toEqual([]);
  });

  it("shows the editor with the caret in it on Edit SQL, and folds it again", async () => {
    const screen = await openAccounts();
    await screen.getByRole("button", { name: "Edit SQL" }).click();
    const editor = screen.getByRole("textbox", { name: /SQL for accounts/ });
    // The editor lives in a shadow root, whose host is what the page calls focused.
    await expect
      .poll(() => document.activeElement?.shadowRoot?.activeElement)
      .toBe(editor.element());
    await screen.getByRole("button", { name: "Show the SQL on one line" }).click();
    await expect.element(editor).not.toBeInTheDocument();
    await expect.element(screen.getByRole("button", { name: "Edit SQL" })).toBeVisible();
  });
});

describe("a table with more rows than one page", () => {
  async function openAccounts(accountRows = 1240) {
    const screen = await mountWindow("fresh", undefined, { accountRows });
    await screen.getByRole("tab", { name: "Explorer" }).click();
    await screen.getByRole("treeitem", { name: /^accounts/ }).click();
    await expect.element(screen.getByRole("grid")).toBeVisible();
    return { screen, pager: screen.getByRole("group", { name: "Rows of the table" }) };
  }
  const firstEmail = (screen: Awaited<ReturnType<typeof mountWindow>>) =>
    screen.getByRole("row").nth(1).getByRole("gridcell").nth(1);

  it("shows the next rows and the ones before, with the focus where it was", async () => {
    const { screen, pager } = await openAccounts();
    await expect.element(pager.getByText(/^Rows 1 to 500/)).toBeVisible();
    const next = pager.getByRole("button", { name: "Next" });
    await next.click();
    await expect.element(pager.getByText(/^Rows 501 to 1,000/)).toBeVisible();
    await expect.element(firstEmail(screen)).toHaveTextContent("user600@example.test");
    await expect.element(screen.getByRole("rowheader", { name: "501", exact: true })).toBeVisible();
    await expect.element(next).toHaveFocus();
    await next.click();
    await expect.element(pager.getByText("Rows 1,001 to 1,240")).toBeVisible();
    await expect.element(next).toHaveAttribute("aria-disabled", "true");
    await pager.getByRole("button", { name: "Previous" }).click();
    await expect.element(pager.getByText(/^Rows 501 to 1,000/)).toBeVisible();
  });

  it("sorts the table and not only the rows that are here", async () => {
    const { screen } = await openAccounts();
    const email = screen.getByRole("columnheader", { name: /^id/ });
    await email.getByRole("button").click();
    await expect.element(email).toHaveAttribute("aria-sort", "ascending");
    await email.getByRole("button").click();
    await expect.element(email).toHaveAttribute("aria-sort", "descending");
    await expect.element(firstEmail(screen)).toHaveTextContent("user1339@example.test");
  });

  it("finds a row that is on no page yet, and comes back when the filter is emptied", async () => {
    const { screen, pager } = await openAccounts();
    const filter = screen.getByRole("searchbox", { name: "Filter the table" });
    await filter.fill("user1300@");
    await screen.getByRole("button", { name: "Search", exact: true }).click();
    await expect.element(pager.getByText("1 matching row")).toBeVisible();
    await expect.element(firstEmail(screen)).toHaveTextContent("user1300@example.test");
    // The value of the filter is not asked for a second time.
    await expect.element(screen.getByText("Parameters")).not.toBeInTheDocument();
    await filter.fill("nobody");
    await userEvent.keyboard("{Enter}");
    await expect.element(pager.getByText("No matching rows")).toBeVisible();
    await expect.element(filter).toHaveFocus();
    await filter.fill("");
    await expect.element(pager.getByText(/^Rows 1 to 500/)).toBeVisible();
  });

  it("comes to the front again as it was left", async () => {
    const { screen, pager } = await openAccounts();
    await pager.getByRole("button", { name: "Next" }).click();
    await expect.element(pager.getByText(/^Rows 501/)).toBeVisible();
    await screen.getByRole("treeitem", { name: /^accounts/ }).click();
    const tabs = screen.getByRole("tablist", { name: "Open tabs" }).getByRole("tab");
    expect(tabs.elements().length).toBe(1);
    await expect.element(pager.getByText(/^Rows 501/)).toBeVisible();
  });

  it("knows the table also when the Explorer was never open", async () => {
    const screen = await mountWindow("fresh", undefined, { accountRows: 1240 });
    await userEvent.keyboard(`{${mod}>}t{/${mod}}`);
    await screen
      .getByRole("textbox", { name: /^SQL for/ })
      .fill('SELECT *\nFROM "accounts"\nORDER BY "id"\nLIMIT 500');
    await screen.getByRole("button", { name: /^Run on Local/ }).click();
    await expect.element(screen.getByText(/^Rows 1 to 500/)).toBeVisible();
  });

  it("needs nothing of this when the whole table is here", async () => {
    const { screen, pager } = await openAccounts(240);
    await expect
      .element(screen.getByRole("searchbox", { name: "Filter loaded rows" }))
      .toBeVisible();
    await expect.element(pager).not.toBeInTheDocument();
  });
});

describe("a tab with several statements", () => {
  it("knows the one that ran, until that one is changed", async () => {
    const screen = await mountWindow();
    await userEvent.keyboard(`{${mod}>}t{/${mod}}`);
    await userEvent.keyboard("SELECT 1 AS a; SELECT 1 AS b");
    await userEvent.keyboard("{Escape}");
    await screen.getByRole("button", { name: /^Run on Local/ }).click();
    await expect.element(screen.getByRole("grid")).toBeVisible();
    await expect.element(screen.getByText("SQL edited since")).not.toBeInTheDocument();
    await screen.getByRole("textbox", { name: /^SQL for/ }).click();
    await userEvent.keyboard(`{${mod}>}a{/${mod}}SELECT 2`);
    await expect.element(screen.getByText("SQL edited since")).toBeVisible();
  });

  it("offers no review for a change of the table itself, which has none", async () => {
    const screen = await mountWindow();
    await userEvent.keyboard(`{${mod}>}t{/${mod}}`);
    await userEvent.keyboard("DROP TABLE accounts");
    await userEvent.keyboard("{Escape}");
    await screen.getByRole("button", { name: /^Run on Local/ }).click();
    await expect.element(screen.getByText(/an INSERT or a DELETE, and nothing else/)).toBeVisible();
    await expect
      .element(screen.getByRole("button", { name: /^Review (this )?change/ }))
      .not.toBeInTheDocument();
  });
});

describe("the rows of a table on Local", () => {
  async function opened(table: string) {
    const screen = await mountWindow();
    await userEvent.keyboard(`{${mod}>}t{/${mod}}`);
    await userEvent.keyboard(`SELECT * FROM ${table}`);
    await userEvent.keyboard("{Escape}");
    await screen.getByRole("button", { name: /^Run on Local/ }).click();
    await expect.element(screen.getByRole("grid")).toBeVisible();
    return screen;
  }

  it("takes a new row from a form, says what is wrong with it and opens its review", async () => {
    const screen = await opened("events");
    await screen.getByRole("button", { name: "Add row" }).click();
    const form = screen.getByRole("form", { name: "New row" });
    await expect.element(form.getByLabelText("id", { exact: true })).toHaveFocus();
    await expect
      .element(form.getByLabelText("id", { exact: true }))
      .toHaveAttribute("placeholder", "Filled in");
    await expect.element(form.getByRole("button", { name: "Review row" })).toBeDisabled();
    await form.getByLabelText("account_id", { exact: true }).fill("one");
    await form.getByRole("button", { name: "Empty text for kind" }).click();
    await userEvent.keyboard("{Escape}");
    await form.getByRole("button", { name: "Review row" }).click();
    await expect
      .element(form.getByRole("alert"))
      .toHaveTextContent("account_id: Write a whole number.");
    await form.getByLabelText("account_id", { exact: true }).fill("7");
    await form.getByLabelText("occurred_at", { exact: true }).fill("2026-12-24");
    await form.getByLabelText("payload", { exact: true }).fill("{}");
    await userEvent.keyboard("{Enter}");
    await expect
      .element(screen.getByRole("heading", { name: "Add a row to events" }))
      .toBeVisible();
    expect(screen.service.proposals.at(-1)?.proposedSql).toContain("VALUES (7, '', ");
  });

  it("deletes the selected rows after a review, from the menu of a cell", async () => {
    const screen = await opened("events");
    const cells = screen.getByRole("gridcell", { name: "signup" });
    await cells.first().click();
    await userEvent.keyboard("{Shift>}{ArrowDown}{/Shift}");
    await userEvent.keyboard("{Shift>}{F10}{/Shift}");
    await screen.getByRole("menuitem", { name: "Delete 2 rows" }).click();
    await expect
      .element(screen.getByRole("heading", { name: "Delete 2 rows from events" }))
      .toBeVisible();
  });

  it("says why the rows of a table stay, and offers no form for it", async () => {
    const screen = await opened("accounts");
    await expect.element(screen.getByRole("button", { name: "Add row" })).not.toBeInTheDocument();
    await screen.getByRole("gridcell").first().click();
    await userEvent.keyboard("{Shift>}{F10}{/Shift}");
    await screen.getByRole("menuitem", { name: "Delete row" }).click();
    await expect
      .element(screen.getByText(/has a restricted column, so Mirno/).first())
      .toBeVisible();
    expect(screen.service.proposals).toHaveLength(0);
  });
});

describe("a tab that was closed", () => {
  const closeKey = `{${mod}>}w{/${mod}}`;
  const reopenKey = `{${mod}>}{Shift>}t{/Shift}{/${mod}}`;

  it("comes back with its text, the last one first", async () => {
    const screen = await mountWindow();
    const tabs = screen.getByRole("tablist", { name: "Open tabs" }).getByRole("tab");
    for (const text of ["SELECT 1", "SELECT 2"]) {
      await userEvent.keyboard(`{${mod}>}t{/${mod}}`);
      await userEvent.keyboard(text);
      await expect
        .element(screen.getByRole("textbox", { name: /^SQL for/ }))
        .toHaveTextContent(text);
      await userEvent.keyboard("{Escape}");
      await userEvent.keyboard(closeKey);
      await expect.element(tabs.first()).not.toBeInTheDocument();
    }
    for (const text of ["SELECT 2", "SELECT 1"]) {
      await userEvent.keyboard(reopenKey);
      await expect
        .element(screen.getByRole("textbox", { name: /^SQL for/ }))
        .toHaveTextContent(text);
    }
    expect(tabs.elements().length).toBe(2);
  });
});

describe("the agent pane", () => {
  const pane = (screen: Awaited<ReturnType<typeof mountWindow>>) =>
    screen.getByRole("complementary", { name: "Agent" });

  it("stays away from a table, and Ask brings it with the table attached", async () => {
    prefs.setLayout(defaultLayout());
    const screen = await mountWindow();
    await screen.getByRole("tab", { name: "Explorer" }).click();
    await screen.getByRole("treeitem", { name: /^accounts/ }).click();
    await expect.element(screen.getByRole("grid")).toBeVisible();
    await expect.element(pane(screen)).not.toBeInTheDocument();
    await screen.getByRole("button", { name: "Ask the agent" }).first().click();
    await expect
      .element(pane(screen).getByRole("textbox", { name: "Message the agent" }))
      .toHaveFocus();
    await expect.element(pane(screen).getByText("accounts", { exact: true })).toBeVisible();
    // Help with a first question comes with the question.
    await expect.element(pane(screen).getByText(/asks before\s+it reads/)).toBeVisible();
  });

  it("is there beside a thread", async () => {
    prefs.setLayout(defaultLayout());
    const screen = await mountWindow("investigation");
    await expect.element(pane(screen)).toBeVisible();
  });
});

describe("a narrow window", () => {
  const project = (screen: Awaited<ReturnType<typeof mountWindow>>) =>
    screen.getByRole("complementary", { name: "Project" });

  beforeEach(async () => {
    await page.viewport(620, 900);
    prefs.setLayout(defaultLayout());
  });

  it("shows the whole target beside Ask, however long the title is", async () => {
    const screen = await mountWindow("investigation", (seed) => {
      for (const artifact of seed.artifacts ?? []) artifact.title = "Signups by country ".repeat(6);
    });
    const ask = screen.getByRole("button", { name: "Ask the agent" });
    await expect.element(ask).toBeVisible();
    const head = ask.element().closest("header")!;
    const allowed = head.querySelector(".perm")!.getBoundingClientRect();
    expect(allowed.right).toBeLessThan(ask.element().getBoundingClientRect().left);
  });

  it("shows the tables when somebody wants to browse them", async () => {
    const screen = await mountWindow();
    await conversation(screen).getByRole("button", { name: "Browse tables" }).click();
    await expect.element(project(screen).getByRole("tree")).toBeVisible();
  });

  it("puts the project pane away once a thread is chosen", async () => {
    const screen = await mountWindow();
    await conversation(screen).getByRole("button", { name: "Show project pane" }).click();
    await project(screen)
      .getByRole("button", { name: /Weekly signups/ })
      .first()
      .click();
    await expect.element(project(screen)).not.toBeInTheDocument();
    await expect.element(conversation(screen)).toBeVisible();
  });
});
