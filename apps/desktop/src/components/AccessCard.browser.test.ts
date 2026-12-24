import { MirnoClient } from "@mirno/contracts";
import { afterEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import { AppState } from "../lib/state/app.svelte";
import AccessCardHarness from "../lib/testing/AccessCardHarness.svelte";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

const apps: AppState[] = [];

/** Drives the real flow: the memory agent asks for access. */
async function setup(
  confirmChoice: "allow" | "cancel" = "allow",
  environment: "production" | "local" = "production",
) {
  const transport = createMemoryTransport(fixture("fresh").seed, {
    confirmDelayMs: 400,
    agentDelayMs: 0,
    confirmChoice,
    asksOnLocal: true,
  });
  const app = new AppState(new MirnoClient(transport));
  apps.push(app);
  await app.start();
  const connection = app.projectConnections.find((c) => c.environment === environment)!;
  await app.setDefaultConnection(connection.id);
  await app.queries.newQueryTab();
  app.threads.composer.text = "Which country gained the most signups last week?";
  await app.threads.composer.send();
  await vi.waitFor(() => expect(app.access.cards.some((c) => c.decision === "pending")).toBe(true));
  return { app, request: app.access.cards[0]!.request };
}

afterEach(() => {
  for (const app of apps.splice(0)) app.dispose();
});

describe("AccessCard", () => {
  it("lists the exact tables, actions and provider, and preselects nothing to allow", async () => {
    const { app, request } = await setup();
    render(AccessCardHarness, { app, requestId: request.id });
    await expect.element(page.getByText("core.signup_comparison")).toBeVisible();
    await expect.element(page.getByText("Run read-only queries")).toBeVisible();
    await expect.element(page.getByText(/Rows you allow leave this device/)).toBeVisible();
    await expect.element(page.getByRole("button", { name: "Allow…" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Deny" })).toBeEnabled();
    await expect.element(page.getByText("Allowed.")).not.toBeInTheDocument();
  });

  it("asks once for a conversation on a local database, and says so", async () => {
    const { app, request } = await setup("allow", "local");
    const answered = (times: number) =>
      vi.waitFor(() => {
        const { messages, running } = app.threads.conversations.active!;
        expect(messages.filter((message) => message.role === "agent")).toHaveLength(times);
        expect(running).toBe(false);
      });
    const screen = await render(AccessCardHarness, { app, requestId: request.id });
    await expect.element(page.getByText(/asks once for this conversation/)).toBeVisible();
    await expect.element(page.getByText(/^Every table/)).toBeVisible();
    await expect.element(page.getByText(/Rows you allow leave this device/)).toBeVisible();
    await screen.getByRole("button", { name: "Allow…" }).click();
    await expect.element(page.getByText("Allowed.")).toBeVisible();
    // A second question in the same conversation is answered without another request.
    await answered(1);
    app.threads.composer.text = "Which country gained the most signups last week?";
    await app.threads.composer.send();
    await answered(2);
    expect(app.access.cards).toHaveLength(1);
  });

  it("promises no more than the tables it names on production", async () => {
    const { app, request } = await setup();
    await render(AccessCardHarness, { app, requestId: request.id });
    await expect.element(page.getByText("core.signup_comparison")).toBeVisible();
    expect(page.getByText(/asks once/).elements()).toHaveLength(0);
  });

  it("folds the columns, and says how many the access includes", async () => {
    const { app, request } = await setup();
    const screen = await render(AccessCardHarness, { app, requestId: request.id });
    await expect.element(screen.getByText(/^Includes \d+ columns?\. Choose/)).toBeVisible();
    await expect.element(screen.getByRole("checkbox").first()).not.toBeInTheDocument();
  });

  it("keeps its hidden text inside, so a long conversation cannot move the window", async () => {
    const { app, request } = await setup();
    render(AccessCardHarness, { app, requestId: request.id });
    await expect.element(page.getByRole("button", { name: "Deny" })).toBeVisible();
    const hidden = [...document.querySelectorAll<HTMLElement>(".mirno-sr-only")];
    expect(hidden.length).toBeGreaterThan(0);
    for (const text of hidden) expect(text.offsetParent).not.toBe(document.body);
  });

  it("waits for the native dialog after Allow… with Deny still available, and says Allowed only when the service does", async () => {
    const { app, request } = await setup();
    const screen = await render(AccessCardHarness, { app, requestId: request.id });
    await screen.getByRole("button", { name: "Allow…" }).click();
    await expect.element(page.getByText("Confirm in the Mirno dialog.")).toBeVisible();
    await expect.element(page.getByRole("button", { name: "Deny" })).toBeEnabled();
    await expect.element(page.getByText("Allowed.")).not.toBeInTheDocument();
    await expect.element(page.getByText("Allowed.")).toBeVisible();
  });

  it("becomes Denied when the native dialog is cancelled", async () => {
    const { app, request } = await setup("cancel");
    const screen = await render(AccessCardHarness, { app, requestId: request.id });
    await screen.getByRole("button", { name: "Allow…" }).click();
    await expect.element(page.getByText("Denied.")).toBeVisible();
    await expect.element(page.getByText("Allowed.")).not.toBeInTheDocument();
  });

  it("turns to Denied at once on Deny", async () => {
    const { app, request } = await setup();
    const screen = await render(AccessCardHarness, { app, requestId: request.id });
    await screen.getByRole("button", { name: "Deny" }).click();
    await expect.element(page.getByText("Denied.")).toBeVisible();
  });

  it("hides exactly the column that was ticked, whatever its name contains", async () => {
    const { app, request } = await setup();
    const state = app.connections.catalogs.get(request.target.connectionId)!;
    const [table] = state.catalog!.tables.filter((t) => t.name === request.tables[0]!.name);
    const odd = { ...table!.columns[0]!, name: "a.first name" };
    app.connections.catalogs.set(request.target.connectionId, {
      ...state,
      catalog: { ...state.catalog!, tables: [{ ...table!, columns: [odd] }] },
    });
    const resolve = vi.spyOn(app.access, "resolve").mockResolvedValue();
    const screen = await render(AccessCardHarness, { app, requestId: request.id });
    await screen.getByText("Includes 1 column. Choose columns to hide").click();
    await screen.getByRole("checkbox", { name: /a\.first name/ }).click();
    await expect.element(screen.getByText("Keeps 1 column hidden. Choose others")).toBeVisible();
    await screen.getByRole("button", { name: "Allow…" }).click();
    expect(resolve).toHaveBeenCalledWith(request.id, true, ["a.first name"]);
  });

  it("keeps a ticked column hidden when the definitions change before Allow…", async () => {
    const { app, request } = await setup();
    const connectionId = request.target.connectionId;
    const state = app.connections.catalogs.get(connectionId)!;
    const [table] = state.catalog!.tables.filter((t) => t.name === request.tables[0]!.name);
    const name = table!.columns[0]!.name;
    const resolve = vi.spyOn(app.access, "resolve").mockResolvedValue();
    const screen = await render(AccessCardHarness, { app, requestId: request.id });
    await screen.getByText(/Choose columns to hide/).click();
    await screen.getByRole("checkbox").first().click();
    app.connections.catalogs.set(connectionId, {
      ...state,
      catalog: { ...state.catalog!, tables: [] },
    });
    await screen.getByRole("button", { name: "Allow…" }).click();
    expect(resolve).toHaveBeenCalledWith(request.id, true, [name]);
  });

  it("connects to read the columns only when the person wants to hide some", async () => {
    const { app, request } = await setup();
    app.connections.catalogs.delete(request.target.connectionId);
    const load = vi.spyOn(app.connections, "loadCatalog");
    const screen = await render(AccessCardHarness, { app, requestId: request.id });
    const choose = screen.getByRole("button", { name: "Choose columns to hide" });
    await expect.element(choose).toBeVisible();
    expect(load).not.toHaveBeenCalled();
    await choose.click();
    await expect.element(screen.getByRole("checkbox").first()).toBeVisible();
  });

  it("says when nobody answered in time", async () => {
    const { app, request } = await setup();
    await render(AccessCardHarness, { app, requestId: request.id });
    app.access.resolved(request.id, "expired");
    await expect.element(page.getByText("Expired.")).toBeVisible();
    await expect.element(page.getByText("Denied.")).not.toBeInTheDocument();
  });
});
