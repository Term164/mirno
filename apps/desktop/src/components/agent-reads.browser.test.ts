import { MirnoClient, type AgentReads, type Connection } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { fixture, type FixtureName } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

/** A window whose local database is one the person added, with what they decided about agents. */
async function open(name: FixtureName, agentReads: AgentReads, over: Partial<Connection> = {}) {
  await page.viewport(1440, 900);
  const { seed } = fixture(name);
  seed.connections = seed.connections.map((connection) =>
    connection.environment === "local"
      ? { ...connection, userDefined: true, agentReads, ...over }
      : connection,
  );
  const local = seed.connections.find((connection) => connection.environment === "local")!;
  seed.projects = seed.projects.map((project) =>
    project.id === local.projectId ? { ...project, defaultConnectionId: local.id } : project,
  );
  const transport = createMemoryTransport(seed, {
    agentDelayMs: 0,
    confirmDelayMs: 20,
    asksOnLocal: agentReads === "ask",
  });
  const client = new MirnoClient(transport);
  const request = vi.spyOn(client, "request");
  await render(App, { client, transport, startupError: null, initial: {} });
  return {
    local,
    sent: (kind: string) => request.mock.calls.map(([r]) => r).filter((r) => r.kind === kind),
  };
}

const settings = () => page.getByRole("button", { name: "Connection settings" });
const message = () => page.getByRole("textbox", { name: "Message the agent" });

describe("a connection closed to agents", () => {
  it("says so where a question would be written, with a way to change it", async () => {
    const { local, sent } = await open("fresh", "never");
    await expect.element(page.getByText(`Agents cannot use ${local.name}.`)).toBeVisible();
    // What an agent would do here, and questions for it, would be untrue.
    expect(page.getByText(/asks before/).elements()).toHaveLength(0);
    expect(page.getByRole("list", { name: "Questions to start with" }).elements()).toHaveLength(0);
    await expect.element(page.getByRole("button", { name: "New SQL tab" })).toBeVisible();
    await message().fill("How many accounts are there?");
    await expect.element(page.getByRole("button", { name: "Send" })).toBeDisabled();
    await settings().click();
    expect(sent("openSetup")).toEqual([
      {
        kind: "openSetup",
        projectId: local.projectId,
        connectionId: local.id,
        otherDatabases: false,
      },
    ]);
    expect(sent("sendPrompt")).toHaveLength(0);
  });
});

describe("a question from an agent on a local connection", () => {
  const card = () => page.getByRole("region", { name: "Access request" });

  async function ask() {
    await message().fill("Which country gained the most signups last week?");
    await page.getByRole("button", { name: "Send" }).click();
    await expect.element(card()).toBeVisible();
  }

  it("leads to the setting that ends the questions", async () => {
    const { local, sent } = await open("fresh", "ask");
    await ask();
    await card().getByRole("button", { name: "Stop asking on this connection" }).click();
    expect(sent("openSetup")).toEqual([
      {
        kind: "openSetup",
        projectId: local.projectId,
        connectionId: local.id,
        otherDatabases: false,
      },
    ]);
  });

  it("offers no setting for a sample, which cannot be edited", async () => {
    await open("fresh", "ask", { userDefined: false });
    await ask();
    expect(
      card()
        .getByRole("button", { name: /Stop asking/ })
        .elements(),
    ).toHaveLength(0);
  });
});

describe("what agents can read without a question", () => {
  it("does not promise a question on the first screen", async () => {
    await open("fresh", "withoutAsking");
    const start = page.getByRole("log", { name: "Conversation" });
    await expect.element(start.getByText(/reads without asking here/)).toBeVisible();
    expect(start.getByText(/asks before/).elements()).toHaveLength(0);
  });

  it("is changed in the connection settings, because taking a grant back would not last", async () => {
    const { local, sent } = await open("fresh", "withoutAsking");
    await message().fill("Which country gained the most signups last week?");
    await page.getByRole("button", { name: "Send" }).click();
    await expect.poll(() => sent("sendPrompt").length).toBe(1);
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("button", { name: "Access grants", exact: true }).click();
    await expect.element(page.getByText(/Reads without asking, as you decided/)).toBeVisible();
    expect(page.getByRole("button", { name: /^Revoke/ }).elements()).toHaveLength(0);
    await settings().click();
    expect(sent("openSetup")).toEqual([
      {
        kind: "openSetup",
        projectId: local.projectId,
        connectionId: local.id,
        otherDatabases: false,
      },
    ]);
  });
});
