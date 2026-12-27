import { MirnoClient, defaults } from "@mirno/contracts";
import { beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { prefs } from "../../lib/prefs.svelte";
import { fixture, type Fixture, type FixtureName } from "../../lib/testing/fixtures";
import { createMemoryTransport } from "../../lib/testing/memory-transport";

async function open(
  name: FixtureName = "first-start",
  change: (seed: Fixture["seed"]) => Fixture["seed"] = (seed) => seed,
) {
  await page.viewport(1280, 800);
  const { seed, open: initial } = fixture(name);
  const transport = createMemoryTransport(change(seed), { agentDelayMs: 0 });
  await render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial,
  });
  return transport;
}

const button = (name: string) => page.getByRole("button", { name, exact: true }).first();
/** Its name goes on with the line below the title. */
const choice = (name: string) =>
  page.getByRole("dialog").getByRole("button", { name, exact: false });
const title = (name: string) => page.getByRole("dialog", { name, exact: true });
const message = () => page.getByRole("textbox", { name: "Message the agent" });

const notInstalled = (seed: Fixture["seed"]): Fixture["seed"] => ({
  ...seed,
  providers: seed.providers.map((p) => ({ ...p, status: { kind: "notInstalled" } })),
});

beforeEach(() => prefs.setWelcomed(false));

describe("the first start", () => {
  it("leads from the welcome to a question about the sample shop", async () => {
    const transport = await open();
    await expect.element(title("Make production less scary.")).toBeVisible();
    await button("Get started").click();
    await expect.element(title("Your agent")).toBeVisible();
    await button("Continue").click();
    await choice("Explore the sample shop").click();
    await expect.element(title("Ask your first question")).toBeVisible();
    await expect.element(page.getByText("Connected to Sample shop · Local")).toBeVisible();
    const question = defaults.sample.questions[1]!;
    await page.getByRole("dialog").getByRole("button", { name: question }).click();
    // It is written for the person, who sends it.
    await expect.element(message()).toHaveValue(question);
    await expect.element(message()).toHaveFocus();
    expect(page.getByRole("dialog").elements()).toHaveLength(0);
    expect(transport.service.log.some((r) => r.kind === "sendPrompt")).toBe(false);
  });

  it("works with the keyboard alone, and each screen starts at its title", async () => {
    await open();
    const heading = (name: string) => page.getByRole("heading", { name, exact: true, level: 1 });
    await expect.element(heading("Make production less scary.")).toHaveFocus();
    await userEvent.keyboard("{Tab}{Tab}");
    await expect.element(button("Get started")).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect.element(heading("Your agent")).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect.element(heading("Your agent")).not.toBeInTheDocument();
    expect(prefs.welcomed).toBe(true);
  });

  it("goes on with Enter alone, up to the choice of a database", async () => {
    const transport = await open();
    await expect.element(title("Make production less scary.")).toBeVisible();
    await userEvent.keyboard("{Enter}");
    await expect.element(title("Your agent")).toBeVisible();
    await userEvent.keyboard("{Enter}");
    // Two ways on here, so the one that Enter takes has the focus.
    await expect.element(choice("Connect a database")).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByText(/The setup window is open/)).toBeVisible();
    expect(transport.service.log.some((r) => r.kind === "openSetup")).toBe(true);
  });

  it("opens Mirno with Enter on the last screen", async () => {
    await open();
    await button("Get started").click();
    await button("Continue").click();
    await choice("Explore the sample shop").click();
    await expect.element(title("Ask your first question")).toBeVisible();
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => page.getByRole("dialog").elements().length).toBe(0);
    await expect.element(message()).toHaveFocus();
  });

  it("does not run through the screens while Enter is held down", async () => {
    await open();
    await expect.element(title("Make production less scary.")).toBeVisible();
    await userEvent.keyboard("{Enter>5/}");
    await expect.element(title("Your agent")).toBeVisible();
  });

  it("leaves Enter to the button that has the focus", async () => {
    await open();
    await button("Get started").click();
    await expect.element(title("Your agent")).toBeVisible();
    (button("Back").element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(title("Make production less scary.")).toBeVisible();
  });

  it("holds back the window underneath", async () => {
    await open();
    await expect.element(title("Make production less scary.")).toBeVisible();
    expect(document.querySelector(".shell")).toHaveAttribute("inert");
    // A shortcut of the window does nothing here.
    await userEvent.keyboard("{Meta>}k{/Meta}{Control>}k{/Control}");
    expect(page.getByRole("dialog").elements()).toHaveLength(1);
    await button("Skip").click();
    await expect.poll(() => document.querySelector(".shell")?.hasAttribute("inert")).toBe(false);
  });

  it("goes on without an agent, and then speaks of tables instead of questions", async () => {
    await open("first-start", notInstalled);
    await button("Get started").click();
    await expect.element(page.getByText(defaults.agents.codex.setup.install)).toBeVisible();
    await button("Continue without an agent").click();
    await choice("Explore the sample shop").click();
    await expect.element(title("Look around first")).toBeVisible();
    await expect
      .element(page.getByRole("list", { name: "Questions to start with" }))
      .not.toBeInTheDocument();
  });

  it("keeps the keyboard in the welcome when an agent is chosen", async () => {
    await open();
    await button("Get started").click();
    await page.getByRole("dialog").getByRole("button", { name: /^Use / }).first().click();
    await expect
      .element(page.getByRole("heading", { name: "Your agent", exact: true, level: 1 }))
      .toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect.poll(() => page.getByRole("dialog").elements().length).toBe(0);
  });

  it("says why the setup window did not open", async () => {
    const transport = await open();
    const send = transport.send.bind(transport);
    transport.send = async (request) =>
      request.kind === "openSetup"
        ? { kind: "error", error: { code: "INTERNAL", message: "No window could be opened." } }
        : send(request);
    await button("Get started").click();
    await button("Continue").click();
    await choice("Connect a database").click();
    await expect
      .element(page.getByRole("alert").getByText("No window could be opened."))
      .toBeVisible();
  });
});

describe("the welcome in Help", () => {
  it("opens again from there, over the settings", async () => {
    prefs.setWelcomed(true);
    await open("fresh");
    await button("Settings").click();
    await button("Help").click();
    await button("Show the welcome again").click();
    await expect.element(title("Make production less scary.")).toBeVisible();
    expect(page.getByRole("dialog").elements()).toHaveLength(1);
  });
});
