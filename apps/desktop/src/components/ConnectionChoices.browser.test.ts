import { MirnoClient } from "@mirno/contracts";
import { beforeEach, expect, it } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import "../app.css";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

const NAME = "warehouse_dump_europe";

beforeEach(() => page.viewport(1280, 800));

/** Opens the menu of connections with one of them from a server that has news. */
async function openMenu() {
  const { seed, open } = fixture("investigation");
  const transport = createMemoryTransport({
    ...seed,
    connections: seed.connections.map((connection) =>
      connection.environment === "productionDump"
        ? {
            ...connection,
            name: NAME,
            server: { id: "srv_1", name: "Dump server" },
            missing: true,
            newOnServer: 1,
          }
        : connection,
    ),
  });
  const client = new MirnoClient(transport);
  const screen = await render(App, { client, transport, startupError: null, initial: open });
  await screen.getByRole("button", { name: /Change the connection for new tabs/ }).click();
  return screen;
}

it("says what is new on a server beside its name", async () => {
  const screen = await openMenu();
  await expect.element(screen.getByText("Dump server · 1 new database")).toBeVisible();
});

it("keeps the name of a database that is gone on one line", async () => {
  const screen = await openMenu();
  const item = screen.getByRole("menuitemradio", { name: new RegExp(NAME) });
  await expect.element(item).toMatchTextContent("Not on the server");
  const name = item.getByText(NAME, { exact: true });
  await expect.element(name).toBeVisible();
  // One box for each line of the text.
  const text = document.createRange();
  text.selectNodeContents(name.element());
  expect(text.getClientRects()).toHaveLength(1);
  const menu = screen.getByRole("menu").element();
  expect(menu.scrollWidth).toBeLessThanOrEqual(menu.clientWidth);
});
