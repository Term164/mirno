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
  localStorage.removeItem("mirno.usedModels");
  prefs.load();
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
  await expect.element(model(/^Standard/)).toHaveAttribute("title", "For everyday questions");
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
  await screen.getByRole("menuitem", { name: "Set up Claude Code Not signed in" }).click();
  await expect.element(screen.getByRole("dialog", { name: "Settings" })).toBeVisible();
});

it("offers a program that lists no models with its own choice", async () => {
  prefs.setProvider("codex", null);
  const { screen, button, model } = await start((list) =>
    list.map((provider) => (provider.id === "codex" ? { ...provider, models: [] } : provider)),
  );
  await expect.element(button).toHaveTextContent("Codex");
  await button.click();
  await expect.element(model(/^Codex$/)).toBeChecked();
  await expect.element(screen.getByText("This model has no levels to choose.")).toBeVisible();
});

const { modelsShownMax } = defaults.composer;
const many = (of: string, count: number): Provider["models"] =>
  Array.from({ length: count }, (_, n) => ({
    id: `${of}${n + 1}`,
    name: `${of} ${n + 1}`,
    description: "A description that says what this model is good for",
    efforts: ["low", "medium", "high", "xhigh", "max"],
  }));
/** As many models as the programs list today, and a program without any before them. */
const crowded = (list: Provider[]): Provider[] => [
  { ...list[0]!, id: "plain", name: "Plain agent", models: [] },
  { ...list[1]!, models: many("Claude", 14) },
  { ...list[0]!, models: many("Codex", 9) },
];

it("shows the usual models of every program without scrolling", async () => {
  await page.viewport(1200, 700);
  const { button, model } = await start(crowded);
  await button.click();
  await expect.element(model(new RegExp(`^Codex ${modelsShownMax}$`))).toBeVisible();
  await expect.element(model(/^Plain agent$/)).toBeVisible();
  const list = document.querySelector(".model-menu .models")!;
  expect(list.scrollHeight).toBe(list.clientHeight);
  const names = [...list.querySelectorAll("[role='menuitemradio']")].map((item) =>
    item.textContent.trim(),
  );
  expect(names[0]).toBe("Claude 1");
  expect(names.at(-1)).toBe("Plain agent");
});

it("keeps the models a person uses in the short list", async () => {
  prefs.setProvider("claude-code", "Claude1");
  const { screen, button, model } = await start(crowded);
  await button.click();
  await expect.element(model(/^Claude 13$/)).not.toBeInTheDocument();
  await expect.element(model(/^Claude 1$/)).toHaveFocus();
  await userEvent.keyboard("{ArrowDown}".repeat(2 * modelsShownMax));
  await expect.element(screen.getByRole("menuitem", { name: "Show all 23 models" })).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await expect.element(model(new RegExp(`^Claude ${modelsShownMax + 1}$`))).toHaveFocus();
  await expect.element(screen.getByText(/^Show all/)).not.toBeInTheDocument();
  await model(/^Claude 13$/).click();
  await model(/^Claude 2$/).click();
  await userEvent.keyboard("{Escape}");
  await button.click();
  await expect.element(model(/^Claude 2$/)).toBeChecked();
  await expect.element(model(/^Claude 13$/)).toBeVisible();
  await expect.element(model(/^Claude 12$/)).not.toBeInTheDocument();
});
