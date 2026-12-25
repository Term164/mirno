import { MirnoClient, defaults, type Provider } from "@mirno/contracts";
import { afterEach, beforeEach, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { defaultLayout } from "../lib/layout";
import { prefs } from "../lib/prefs.svelte";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

function reset(): void {
  prefs.setLayout({ ...defaultLayout(), agentOpen: true });
  prefs.setProvider(null, null);
  prefs.setEffort(null);
}

beforeEach(async () => {
  await page.viewport(1440, 900);
  reset();
});
afterEach(reset);

async function start(change: (list: Provider[]) => Provider[] = (list) => list) {
  const { seed, open } = fixture("investigation");
  const transport = createMemoryTransport(
    { ...seed, providers: change(seed.providers) },
    { agentDelayMs: 0, streamDelayMs: 0 },
  );
  const client = new MirnoClient(transport);
  const screen = await render(App, { client, transport, startupError: null, initial: open });
  const button = screen.getByRole("button", { name: /^Agent and model/ });
  await expect.element(button).toBeVisible();
  const model = (name: RegExp) => screen.getByRole("menuitemradio", { name });
  return { screen, button, model };
}

it("shows who answers, and lets a person choose a model and how hard it thinks", async () => {
  const { screen, button, model } = await start();
  await expect.element(button).toHaveTextContent("Standard");
  await button.click();
  await expect.element(model(/^Standard/)).toBeChecked();
  await expect.element(screen.getByText("For everyday questions")).toBeVisible();
  await expect.element(model(/^Automatic/)).toBeChecked();
  await expect.element(model(/^Max/)).not.toBeInTheDocument();

  // It stays open, so that both can be chosen, and shows the levels of the new model.
  await model(/^Large/).click();
  await expect.element(model(/^Large/)).toBeChecked();
  await model(/^Max/).click();
  await expect.element(button).toHaveTextContent("Large · Max");
  await expect
    .element(button)
    .toHaveAccessibleName("Agent and model: Claude Code, Large · Max. Change");
  expect([prefs.provider, prefs.model, prefs.effort]).toEqual(["claude-code", "large", "max"]);

  await model(/^Automatic/).click();
  await expect.element(button).toHaveAccessibleName("Agent and model: Claude Code, Large. Change");
  expect(prefs.effort).toBeNull();
  await userEvent.keyboard("{Escape}");
  await expect.element(model(/^Large/)).not.toBeInTheDocument();
  await expect.element(button).toHaveFocus();
});

it("works from the keyboard, with the choice of now in focus", async () => {
  prefs.setProvider("claude-code", "small");
  const { button, model } = await start();
  await button.click();
  await expect.element(model(/^Small/)).toHaveFocus();
  await userEvent.keyboard("{ArrowUp}{Enter}");
  await expect.element(button).toHaveTextContent("Large");
  await userEvent.keyboard("{ArrowRight}");
  await expect.element(model(/^Automatic/)).toHaveFocus();
  await userEvent.keyboard("{ArrowDown}{ArrowDown}{Enter}");
  await expect.element(button).toHaveTextContent("Large · High");
  await userEvent.keyboard("{ArrowLeft}");
  await expect.element(model(/^Large/)).toHaveFocus();
  // Opened with a key, the menu would start at its first item.
  await userEvent.keyboard("{Escape}");
  await expect.element(button).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await expect.element(model(/^Large/)).toHaveFocus();
});

it("opens with its shortcut, also when the pane is hidden", async () => {
  prefs.setLayout({ ...defaultLayout(), agentOpen: false });
  const { seed, open } = fixture("investigation");
  const transport = createMemoryTransport(seed, { agentDelayMs: 0, streamDelayMs: 0 });
  const client = new MirnoClient(transport);
  const screen = await render(App, { client, transport, startupError: null, initial: open });
  await expect.element(screen.getByRole("tablist")).toBeVisible();
  await userEvent.keyboard("{ControlOrMeta>}{Shift>}m{/Shift}{/ControlOrMeta}");
  await expect.element(screen.getByRole("menuitemradio", { name: /^Standard/ })).toHaveFocus();
});

it("says why a program cannot be chosen, and leads to its setup", async () => {
  const { screen, button } = await start((list) =>
    list.map((provider) =>
      provider.id === "claude-code"
        ? { ...provider, status: { kind: "notAuthenticated", version: "1.0.0" }, models: [] }
        : provider,
    ),
  );
  await button.click();
  await expect.element(screen.getByText("Not signed in")).toBeVisible();
  await screen.getByRole("menuitem", { name: "Set up Claude Code" }).click();
  await expect.element(screen.getByRole("dialog", { name: "Settings" })).toBeVisible();
});

it("offers a program that lists no models with its own choice", async () => {
  prefs.setProvider("codex", null);
  const { screen, button, model } = await start((list) =>
    list.map((provider) => (provider.id === "codex" ? { ...provider, models: [] } : provider)),
  );
  await expect.element(button).toHaveTextContent("Codex");
  await button.click();
  await expect.element(model(/^Default model/)).toBeChecked();
  await expect.element(screen.getByText("This model has no levels to choose.")).toBeVisible();
});

it("shows a long list a few at a time, and always the chosen one", async () => {
  const { modelsShownMax } = defaults.composer;
  const [last, hidden] = [modelsShownMax + 3, modelsShownMax + 1];
  prefs.setProvider("codex", `m${last}`);
  const models = Array.from({ length: last }, (_, n) => ({
    id: `m${n + 1}`,
    name: `Model ${n + 1}`,
    description: null,
    efforts: [],
  }));
  const { screen, button, model } = await start((list) =>
    list.map((provider) => (provider.id === "codex" ? { ...provider, models } : provider)),
  );
  await button.click();
  await expect.element(model(new RegExp(`^Model ${modelsShownMax}$`))).toBeVisible();
  await expect.element(model(new RegExp(`^Model ${last}$`))).toHaveFocus();
  await expect.element(model(new RegExp(`^Model ${hidden}$`))).not.toBeInTheDocument();
  await screen.getByRole("menuitem", { name: "Show 2 more models" }).click();
  await expect.element(model(new RegExp(`^Model ${hidden}$`))).toHaveFocus();
  await expect.element(screen.getByText(/^Show \d+ more/)).not.toBeInTheDocument();
  await userEvent.keyboard("{Escape}");
  await button.click();
  await expect.element(screen.getByText("Show 2 more models")).toBeVisible();
});
