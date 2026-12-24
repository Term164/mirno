import "../../app.css";
import { defaults } from "@mirno/contracts";
import { BUILT_IN_THEMES, parseThemeFile, themeFile } from "@mirno/views/plain";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import { prefs } from "../../lib/prefs.svelte";
import AppearanceSection from "./AppearanceSection.svelte";

const mocha = BUILT_IN_THEMES.find((theme) => theme.id === "catppuccin-mocha")!;
const file = (change: Record<string, unknown>, name = "theme.json") =>
  new File([JSON.stringify({ ...themeFile(mocha), ...change })], name, {
    type: "application/json",
  });
const add = (theme: File) => userEvent.upload(page.getByLabelText("Theme file"), theme);
/** What the notice says that refuses a theme, once it shows. */
const refusal = () => page.getByRole("alert").elements()[0]?.textContent ?? "";
const radio = (name: string) => page.getByRole("radio", { name, exact: true });

beforeEach(async () => {
  localStorage.clear();
  prefs.load();
  await render(AppearanceSection, {});
});

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
  prefs.load();
});

describe("the appearance settings", () => {
  it("offer each theme under its kind, with Mirno's own chosen", async () => {
    const names = (legend: string) =>
      [
        ...page
          .getByRole("radiogroup", { name: legend, exact: true })
          .element()
          .querySelectorAll("label"),
      ].map((label) => label.textContent.replace("Aa", "").trim());
    expect(names("Light theme")).toEqual(["Mirno Light", "Catppuccin Latte"]);
    expect(names("Dark theme")).toEqual([
      "Mirno Dark",
      "Catppuccin Frappé",
      "Catppuccin Macchiato",
      "Catppuccin Mocha",
    ]);
    await expect.element(radio("Mirno Light")).toBeChecked();
    await expect.element(radio("Mirno Dark")).toBeChecked();
  });

  it("choose a theme with the keyboard", async () => {
    await userEvent.click(radio("Dark"));
    (radio("Mirno Dark").element() as HTMLElement).focus();
    await userEvent.keyboard("{ArrowRight}{ArrowRight}{ArrowRight}");
    await expect.element(radio("Catppuccin Mocha")).toBeChecked();
    expect(prefs.themeFor("dark")).toBe(mocha);
    expect(document.documentElement.dataset["themeId"]).toBe(mocha.id);
    await expect.element(page.getByText("Shown now")).toBeVisible();
  });

  it("draw each picture with the colours of its own theme", () => {
    const picture = radio("Catppuccin Mocha")
      .element()
      .closest("label")!
      .querySelector("[data-theme]")!;
    const surface = getComputedStyle(picture.querySelector(".surface")!).backgroundColor;
    const [r, g, b] = [1, 3, 5].map((at) => parseInt(mocha.colors.surface.slice(at, at + 2), 16));
    expect(surface).toBe(`rgb(${r}, ${g}, ${b})`);
    expect(picture.getAttribute("aria-hidden")).toBe("true");
  });

  it("add a theme from a file, say so, and remove it again", async () => {
    await add(file({ name: "Evening" }));
    await expect
      .element(page.getByRole("status"))
      .toHaveTextContent("Evening was added It is now the dark theme.");
    await expect.element(radio("Evening")).toBeChecked();
    await userEvent.click(page.getByRole("button", { name: "Remove Evening" }));
    await expect.element(radio("Evening")).not.toBeInTheDocument();
    await expect.element(radio("Mirno Dark")).toBeChecked();
    expect(page.getByRole("button", { name: /^Remove/ }).elements()).toEqual([]);
  });

  it("say which colour is the reason when a theme is refused", async () => {
    await add(file({ name: "Faint", colors: { ...mocha.colors, review: "#3a3b4d" } }));
    await expect.poll(refusal).toContain("The theme was not added");
    expect(refusal()).toMatch(/review on canvas has a contrast of 1\.\d:1\. Text needs 4\.5:1\./);
    expect(prefs.customThemes).toEqual([]);
  });

  it("refuse a file that is too large without reading it", async () => {
    const text = vi.spyOn(File.prototype, "text");
    await add(file({ name: "n".repeat(defaults.themes.fileMaxBytes) }));
    await expect.poll(refusal).toContain("The file is larger than 16 KB.");
    expect(text).not.toHaveBeenCalled();
  });

  it("show a name from a file as text, never as markup", async () => {
    const name = "<img src=x onerror=document.title=1>";
    await add(file({ name }));
    await expect.element(radio(name)).toBeChecked();
    expect(document.querySelector("img")).toBeNull();
    expect(document.title).not.toBe("1");
  });

  it("copy the chosen theme as a file that it would take back", async () => {
    const written = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
    await userEvent.click(radio("Catppuccin Mocha"));
    await userEvent.click(page.getByRole("button", { name: "Copy dark theme" }));
    await expect.element(page.getByRole("button", { name: "Copied" })).toBeVisible();
    const text = written.mock.calls[0]![0];
    expect(parseThemeFile(text)).toEqual({ theme: { ...mocha, id: `custom:${mocha.name}` } });
  });

  it("show the text when the clipboard does not take it", async () => {
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new Error("refused"));
    await userEvent.click(page.getByRole("button", { name: "Copy light theme" }));
    const box = page.getByRole("textbox", { name: "Mirno Light as JSON" });
    await expect.element(box).toBeVisible();
    expect((box.element() as HTMLTextAreaElement).value).toContain(`"name": "Mirno Light"`);
  });
});
