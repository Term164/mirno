import { MirnoClient } from "@mirno/contracts";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { prefs } from "../lib/prefs.svelte";
import { AppState } from "../lib/state/app.svelte";
import type { UiMessage } from "../lib/state/conversation.svelte";
import { fixture, type FixtureName } from "../lib/testing/fixtures";
import MessageHarness from "../lib/testing/MessageHarness.svelte";
import { createMemoryTransport } from "../lib/testing/memory-transport";

/** A window with what it asked of the service. */
async function open(name: FixtureName = "fresh", agentDelayMs = 0) {
  // Wide enough for the conversation to stand beside a tab.
  await page.viewport(1440, 900);
  const { seed, open: initial } = fixture(name);
  const transport = createMemoryTransport(seed, { agentDelayMs });
  const client = new MirnoClient(transport);
  const request = vi.spyOn(client, "request");
  await render(App, { client, transport, startupError: null, initial });
  const requests = () => request.mock.calls.map(([r]) => r);
  return {
    sent: () => requests().filter((r) => r.kind === "sendPrompt"),
    runs: () => requests().filter((r) => r.kind === "runArtifact"),
    service: transport.service,
  };
}

const button = (name: string | RegExp) =>
  page.getByRole("button", { name, exact: typeof name === "string" }).first();
const region = (name: string) => page.getByRole("region", { name, exact: true });
const field = (name: string) => page.getByRole("textbox", { name, exact: true });
const editor = () => page.getByRole("textbox", { name: /^SQL/ }).first();

async function write(sql: string): Promise<void> {
  await button("New SQL tab").click();
  await editor().click();
  await userEvent.keyboard(sql);
}

async function rows(): Promise<void> {
  await write("SELECT * FROM accounts");
  await button(/^Run/).click();
  await expect.element(button("Describe a change")).toBeVisible();
}

// Whether the conversation is open is kept between windows.
beforeEach(() => prefs.setLayout({ ...prefs.layout, agentOpen: null }));

describe("a query that failed", () => {
  const answer = () => region("Query from the agent");

  it("is corrected by the agent and runs here once the person says so", async () => {
    const window = await open();
    await write("SELECT * FROM acounts");
    await button(/^Run/).click();
    await button("Fix it for me").click();
    await expect.element(answer().getByText("Corrected query")).toBeVisible();
    expect(window.sent()).toHaveLength(1);
    expect(window.sent()[0]).toMatchObject({
      attachments: [],
      about: {
        kind: "statement",
        sql: "SELECT * FROM acounts",
        problem: expect.stringContaining("acounts does not exist"),
      },
    });
    // The text of the person is theirs until they take the correction.
    await expect.element(editor()).toHaveTextContent("SELECT * FROM acounts");
    const before = window.runs().length;
    await answer().getByRole("button", { name: "Run it here" }).click();
    await expect.element(editor()).toHaveTextContent("SELECT * FROM accounts");
    await expect.element(page.getByRole("grid")).toBeVisible();
    expect(window.runs()).toHaveLength(before + 1);
    expect(answer().elements()).toHaveLength(0);
    // The tab the agent made for it was never looked at, so it does not stay.
    await expect
      .poll(() => page.getByRole("tab", { name: /Corrected query/ }).elements())
      .toHaveLength(0);
  });

  it("changes only its own statement", async () => {
    await open();
    await write("SELECT 1; SELECT * FROM acounts");
    await button(/^Run/).click();
    await button("Fix it for me").click();
    await answer().getByRole("button", { name: "Run it here" }).click();
    await expect.element(editor()).toHaveTextContent("SELECT 1; SELECT * FROM accounts");
  });

  it("offers no correction for a problem that no other SQL solves", async () => {
    await open();
    await write("DELETE FROM accounts");
    await button(/^Run/).click();
    await expect.element(page.getByRole("alert").first()).toBeVisible();
    expect(page.getByRole("button", { name: "Fix it for me" }).elements()).toHaveLength(0);
  });

  it("leaves nothing of an answer behind once something else ran", async () => {
    await open();
    await write("SELECT * FROM acounts");
    await button(/^Run/).click();
    await button("Fix it for me").click();
    await expect.element(answer().getByText("Corrected query")).toBeVisible();
    await editor().click();
    await userEvent.keyboard("{ControlOrMeta>}a{/ControlOrMeta}SELECT * FROM nothing");
    await button(/^Run/).click();
    await expect.element(page.getByText(/The table nothing does not exist/).first()).toBeVisible();
    expect(answer().elements()).toHaveLength(0);
  });

  it("does not send SQL that names a restricted column, and says why", async () => {
    const window = await open();
    await write("SELECT recovery_code FROM acounts");
    await button(/^Run/).click();
    await button("Fix it for me").click();
    await expect.element(page.getByText(/names a restricted column/)).toBeVisible();
    const thread = window.sent()[0]!.threadId;
    expect(window.service.messages.get(thread) ?? []).toHaveLength(0);
  });
});

describe("a new SQL tab", () => {
  it("has the agent write the query from a sentence", async () => {
    const window = await open();
    await button("New SQL tab").click();
    await field("Describe what you want to know").fill("Which country gained the most signups?");
    await userEvent.keyboard("{Enter}");
    const answer = region("Query from the agent");
    await answer.getByRole("button", { name: "Run it here" }).click();
    await expect.poll(() => editor().element().textContent).toContain("signup_comparison");
    // An empty editor has nothing to send along.
    expect(window.sent()[0]?.about).toBeUndefined();
  });
});

describe("rows of a table", () => {
  it("get a drafted change that only a person can decide on", async () => {
    const window = await open();
    await rows();
    await button("Describe a change").click();
    await expect.element(field("Describe a change")).toHaveFocus();
    await field("Describe a change").fill("Set status to inactive where id is 3");
    await userEvent.keyboard("{Enter}");
    const answer = region("Change from the agent");
    await expect.element(answer.getByRole("button", { name: "Review change" })).toBeVisible();
    await expect.element(answer.getByText("Draft", { exact: true })).toBeVisible();
    // The tab may hold back its SQL, so the name of the table goes along.
    expect(window.sent()[0]).toMatchObject({
      attachments: [expect.any(String)],
      about: { kind: "table", table: { name: "accounts" } },
    });
    // What the agent looked up on its way stays in the conversation, and leaves no tab behind.
    await expect
      .poll(() => page.getByRole("tab", { name: /Rows to change/ }).elements())
      .toHaveLength(0);
    expect(answer.getByText("Rows to change").elements()).toHaveLength(0);
    // Beside the conversation it stands in one place only.
    await button("Ask the agent").click();
    await expect
      .element(page.getByText("Shown in the tab beside this conversation."))
      .toBeVisible();
    await expect.element(page.getByText("Open it to see its rows.")).toBeVisible();
    expect(page.getByRole("button", { name: "Review change" }).elements()).toHaveLength(1);
    await button("Describe another change").click();
    await expect.element(field("Describe a change")).toHaveFocus();
    expect(window.service.receipts).toHaveLength(0);
    expect(window.service.proposals.at(-1)?.state.kind).toBe("draft");
    expect(window.service.proposals.at(-1)?.proposedSql).toContain('WHERE "id" = 3');
  });

  it("offer it only while they are shown", async () => {
    await open();
    await rows();
    await page.getByRole("tab", { name: "Chart" }).click();
    expect(page.getByRole("button", { name: "Describe a change" }).elements()).toHaveLength(0);
  });
});

describe("the plan of a statement", () => {
  it("is explained by the agent, and can still be read by hand", async () => {
    const window = await open();
    await rows();
    await page.getByRole("tab", { name: "Explain" }).click();
    await button("Explain it to me").click();
    const answer = region("Explanation from the agent");
    await expect.element(answer.getByText(/did not run the statement/)).toBeVisible();
    expect(window.sent()[0]?.about).toMatchObject({ kind: "statement", problem: null });
    await button("Show me the plan").click();
    await expect.element(page.getByText("Plan for the statement")).toBeVisible();
  });
});

describe("the structure of a table", () => {
  it("is described by the agent, for each table on its own", async () => {
    const window = await open();
    await page.getByRole("tab", { name: "Explorer" }).click();
    await page
      .getByRole("treeitem", { name: /^accounts/ })
      .first()
      .hover();
    await button("Structure of accounts").click();
    await button("What is it for?").click();
    await expect.element(region("About accounts").getByText(/9 columns/)).toBeVisible();
    expect(window.sent()[0]?.about).toMatchObject({ kind: "table", table: { name: "accounts" } });
    await page
      .getByRole("treeitem", { name: /^events/ })
      .first()
      .hover();
    await button("Structure of events").click();
    await expect.element(button("What is it for?")).toBeVisible();
    expect(region("About events").elements()).toHaveLength(0);
  });
});

describe("a change to review", () => {
  it("is looked at by the agent, below the buttons that decide", async () => {
    const window = await open("preview");
    await button("Collapse agent pane").click();
    const review = button(/^Review change|^Approve/);
    await expect.element(review).toBeVisible();
    const before = review.element().getBoundingClientRect().top;
    await button("What should I check?").click();
    const answer = region("About this change");
    await expect.element(answer.getByText(/The decision is yours/)).toBeVisible();
    expect(review.element().getBoundingClientRect().top).toBe(before);
    expect(answer.element().getBoundingClientRect().top).toBeGreaterThan(before);
    expect(window.sent()[0]?.about).toMatchObject({ kind: "change" });
    expect(window.service.receipts).toHaveLength(0);
  });
});

/** An answer as it stands in the window, with nothing left to come. */
const answerWith = (parts: UiMessage["parts"]): UiMessage => ({
  id: "msg_answer",
  role: "agent",
  author: "Codex",
  target: null,
  createdAt: "2026-12-24T12:00:00Z",
  parts,
  streaming: false,
  outcome: "completed",
  error: null,
  turnId: null,
});

describe("a map in the answer about a table", () => {
  it("is left out of the tab when the table connects to nothing", async () => {
    const app = new AppState(new MirnoClient(createMemoryTransport(fixture("fresh").seed)));
    const table = { schema: "core", name: "accounts" };
    const events = { schema: "core", name: "events" };
    const drawn = async (tables: (typeof table)[], place: "conversation" | "tab") => {
      const connectionId = "con_lumen_local";
      const message = answerWith([
        { kind: "map", connectionId, asked: [table], tables },
        { kind: "text", text: "The answer." },
      ]);
      const shown = await render(MessageHarness, { app, message, place });
      const text = shown.container.textContent ?? "";
      await shown.unmount();
      return text.includes("How accounts connects");
    };
    expect(await drawn([table], "tab")).toBe(false);
    expect(await drawn([table, events], "tab")).toBe(true);
    expect(await drawn([table], "conversation")).toBe(true);
    app.dispose();
  });
});

describe("notes of Mirno in an answer", () => {
  it("stand once, and below the answer in a tab", async () => {
    const note = "Allowed reads on Local automatically because it is a local database.";
    const app = new AppState(new MirnoClient(createMemoryTransport(fixture("fresh").seed)));
    const message = answerWith([
      { kind: "notice", text: note },
      { kind: "text", text: "The answer." },
      { kind: "notice", text: note },
    ]);
    for (const place of ["conversation", "tab"] as const) {
      const shown = await render(MessageHarness, { app, message, place });
      const text = shown.container.textContent ?? "";
      expect(text.split(note)).toHaveLength(2);
      expect(text.indexOf(note) > text.indexOf("The answer.")).toBe(place === "tab");
      await shown.unmount();
    }
    app.dispose();
  });
});
