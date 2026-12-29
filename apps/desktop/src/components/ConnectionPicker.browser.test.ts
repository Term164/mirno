import { MirnoClient, type Connection } from "@mirno/contracts";
import { beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import "../app.css";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

const LONG = "warehouse_dump_europe_with_everything_from_the_first_quarter_until_now";
const COUNT = 25;
const nameOf = (index: number) => `crm_dump_${String(index).padStart(2, "0")}`;
const LAST = nameOf(COUNT - 1);
const server = { id: "srv_1", name: "Dump server" };

beforeEach(() => page.viewport(1280, 800));

const { seed, open: initial } = fixture("investigation");
const dump = seed.connections.find((one) => one.environment === "productionDump")!;
const fromServer = (index: number, more: Partial<Connection> = {}): Connection => ({
  ...dump,
  id: `con_dump_${index}`,
  name: nameOf(index),
  dialect: "postgres",
  userDefined: true,
  server,
  ...more,
});

/** The window with a server of many databases, beside the connections of the sample. */
async function open(more: (index: number) => Partial<Connection> = () => ({}), count = COUNT) {
  const dumps = Array.from({ length: count }, (_, index) => fromServer(index, more(index)));
  const transport = createMemoryTransport({
    ...seed,
    connections: [...seed.connections, ...dumps],
  });
  const client = new MirnoClient(transport);
  await render(App, { client, transport, startupError: null, initial });
  const sent = (kind: string) => transport.service.log.filter((one) => one.kind === kind);
  return { sent };
}

const sidebar = page.getByRole("complementary", { name: "Project" });
const inSidebar = page.getByRole("button", { name: /Change the current database/ });
const underChat = page.getByRole("button", { name: /Change the database for your question/ });
const search = page.getByRole("combobox", { name: "Search databases" });
const list = page.getByRole("listbox", { name: "Databases" });
const option = (name: string | RegExp) => list.getByRole("option", { name });

/** Whether all of it is inside the list and inside the window. */
function inView(element: Element): boolean {
  const box = element.getBoundingClientRect();
  const frame = list.element().getBoundingClientRect();
  return (
    box.top >= frame.top - 1 && box.bottom <= frame.bottom + 1 && frame.bottom <= window.innerHeight
  );
}

describe("the picker of databases", () => {
  for (const [width, height] of [
    [1280, 800],
    [820, 560],
  ] as const) {
    it(`reaches the last of many databases at ${width} by ${height}`, async () => {
      await page.viewport(width, height);
      await open();
      await inSidebar.click();
      await expect.element(search).toHaveFocus();
      await userEvent.keyboard("{End}");
      const last = option(new RegExp(LAST));
      await expect.element(last).toHaveAttribute("aria-selected", "true");
      expect(inView(last.element())).toBe(true);
      const add = page.getByRole("button", { name: "Add a connection…" });
      expect(add.element().getBoundingClientRect().bottom).toBeLessThanOrEqual(height);
    });
  }

  it("finds a database by a part of its name and takes it with Enter", async () => {
    const { sent } = await open();
    await inSidebar.click();
    await search.fill("dump 24");
    await expect.element(option(new RegExp(LAST))).toBeVisible();
    expect(list.getByRole("option").elements()).toHaveLength(1);
    await userEvent.keyboard("{Enter}");
    await expect.element(list).not.toBeInTheDocument();
    expect(sent("setDefaultConnection")).toMatchObject([{ connectionId: `con_dump_${COUNT - 1}` }]);
    // One choice for the chat, for new tabs and for the Explorer.
    await expect.element(inSidebar).toMatchTextContent(LAST);
    await expect.element(underChat).toMatchTextContent(LAST);
    await expect.element(inSidebar).toHaveFocus();
  });

  it.each([
    ["beside a tab", false],
    ["in the middle of the window", true],
  ])("stays where it opened while the list gets shorter, %s", async (_, alone) => {
    await open();
    if (alone) await page.getByRole("button", { name: "Show only the conversation" }).click();
    await underChat.click();
    await expect.element(search).toHaveFocus();
    const top = () => Math.round(search.element().getBoundingClientRect().top);
    const opened = top();
    await search.fill("dump 24");
    await expect.poll(() => list.getByRole("option").elements().length).toBe(1);
    // The place is worked out after the list was drawn.
    await new Promise((done) => setTimeout(done, 100));
    expect(top()).toBe(opened);
    await search.fill("");
    await expect.poll(() => list.getByRole("option").elements().length).toBeGreaterThan(COUNT);
    await new Promise((done) => setTimeout(done, 100));
    expect(top()).toBe(opened);
  });

  it("says so when no database fits the search", async () => {
    await open();
    await inSidebar.click();
    await search.fill("payroll");
    await expect.element(page.getByText("No database has this in its name.")).toBeVisible();
    await userEvent.keyboard("{Enter}");
    await expect.element(search).toBeVisible();
  });

  it("opens from the name under the chat box, for the next question", async () => {
    await open();
    await underChat.click();
    await search.fill(LAST);
    await userEvent.keyboard("{Enter}");
    await expect.element(underChat).toMatchTextContent(LAST);
    await expect.element(underChat).toHaveFocus();
  });

  it("takes the current database for the next question, also while a tab has another one", async () => {
    const { sent } = await open();
    // The tab in front came with a database of its own.
    await expect.element(underChat).toMatchTextContent("Production");
    await expect.element(inSidebar).toMatchTextContent("New tabs · Local");
    await inSidebar.click();
    await option(/^Local/).click();
    await expect.element(underChat).toMatchTextContent("Local");
    expect(sent("setDefaultConnection")).toHaveLength(1);
  });

  it("names the label once for a server whose databases share it", async () => {
    await open();
    await inSidebar.click();
    const group = list.getByRole("group", { name: /Dump server/ });
    expect(group.getByText("Production dump").elements()).toHaveLength(1);
    await expect.element(group).toHaveAccessibleName(/Dump server.*Production dump/);
  });

  it("names the label of each database when they differ", async () => {
    await open((index) => (index === 0 ? { environment: "production" } : {}), 3);
    await inSidebar.click();
    const group = list.getByRole("group", { name: /Dump server/ });
    expect(group.getByText("Production dump").elements()).toHaveLength(2);
    await expect.element(option(new RegExp(nameOf(0)))).toMatchTextContent("Production");
  });

  it("shows the name in the sidebar on one line and its label on the next", async () => {
    await page.viewport(820, 560);
    await open();
    await inSidebar.click();
    await search.fill(LAST);
    await userEvent.keyboard("{Enter}");
    await expect.element(inSidebar).toMatchTextContent(LAST);
    const line = (text: string) => {
      const range = document.createRange();
      range.selectNodeContents(inSidebar.getByText(text, { exact: true }).element());
      return range.getBoundingClientRect();
    };
    const [name, label] = [line(LAST), line("Production dump")];
    expect(label.top).toBeGreaterThanOrEqual(name.bottom - 1);
    // A tab in front has another database, so its purpose stands before the name.
    expect(label.left).toBeLessThanOrEqual(name.left);
    expect(label.right).toBeLessThanOrEqual(inSidebar.element().getBoundingClientRect().right);
  });

  for (const name of ["Local", "Sandbox", "Production dump", "Production"]) {
    it(`keeps ${name} inside the button in the sidebar`, async () => {
      await page.viewport(820, 560);
      await open(() => ({}), 0);
      await inSidebar.click();
      await option(new RegExp(`^${name}(?! dump)`)).click();
      await expect.element(inSidebar).toMatchTextContent(name);
      const button = inSidebar.element();
      const arrow = button.querySelector(":scope > svg")!.getBoundingClientRect();
      for (const part of button.querySelectorAll(".badge .env, .badge .perm, .badge .name")) {
        const text = document.createRange();
        text.selectNodeContents(part);
        expect(text.getBoundingClientRect().right).toBeLessThanOrEqual(arrow.left);
      }
    });
  }

  it("does not say a name that only repeats the label", async () => {
    await open(() => ({}), 1);
    await inSidebar.click();
    expect(
      option(/^Local/)
        .getByText("Local", { exact: true })
        .elements(),
    ).toHaveLength(1);
    await expect.element(option(/^Local/)).toMatchTextContent("Review changes");
  });

  it("has no search for a few databases, and the arrow keys still work", async () => {
    const { sent } = await open(() => ({}), 1);
    await inSidebar.click();
    await expect.element(list).toHaveFocus();
    await expect.element(search).not.toBeInTheDocument();
    await userEvent.keyboard("{End}{Enter}");
    expect(sent("setDefaultConnection")).toMatchObject([{ connectionId: "con_dump_0" }]);
  });

  it("says what is new on a server and what is gone", async () => {
    await open((index) => (index === 0 ? { missing: true, newOnServer: 2 } : {}), 2);
    await inSidebar.click();
    await expect.element(list.getByText("2 new databases")).toBeVisible();
    await expect.element(option(new RegExp(nameOf(0)))).toMatchTextContent("Not on the server");
  });

  it("keeps a long name beside the check mark", async () => {
    await open((index) => (index === 0 ? { name: LONG, environment: "sandbox" } : {}), 2);
    await inSidebar.click();
    const row = option(new RegExp(LONG)).element();
    const [mark, text] = [...row.children].map((part) => part.getBoundingClientRect());
    expect(text!.left).toBeGreaterThanOrEqual(mark!.right);
    expect(text!.top).toBeLessThan(mark!.bottom);
    expect(list.element().scrollWidth).toBeLessThanOrEqual(list.element().clientWidth);
  });

  it("leads to more databases of the same server", async () => {
    const { sent } = await open(() => ({}), 2);
    await inSidebar.click();
    const more = page.getByRole("button", { name: "Add databases from this server…" });
    // The sample is not on a server.
    await expect.element(more).not.toBeInTheDocument();
    await option(new RegExp(nameOf(1))).click();
    await inSidebar.click();
    await more.click();
    expect(sent("openSetup")).toMatchObject([{ connectionId: "con_dump_1", otherDatabases: true }]);
  });

  it("is the only menu of connections beside the lists", async () => {
    await open();
    await sidebar.getByRole("tab", { name: "Explorer" }).click();
    expect(sidebar.getByRole("button", { name: /database|connection/i }).elements()).toHaveLength(
      1,
    );
  });
});
