import "../../app.css";
import { defaults } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import { codeFont } from "../../lib/code-font.svelte";
import { fontFile } from "../../lib/testing/font-files";
import CodeFontPicker from "./CodeFontPicker.svelte";

const radio = (name: string) => page.getByRole("radio", { name, exact: true });
const add = (file: File) => userEvent.upload(page.getByLabelText("Font file"), file);
const said = (role: "status" | "alert") => page.getByRole(role).elements()[0]?.textContent ?? "";
const sample = () => page.getByRole("figure", { name: "Sample" }).element();
const sampleStyle = () => getComputedStyle(sample().querySelector("code")!);

async function clean(): Promise<void> {
  await codeFont.removeOwn();
  localStorage.clear();
  await codeFont.load();
}
beforeEach(async () => {
  await clean();
  await render(CodeFontPicker, {});
});
afterEach(clean);

describe("the choice of a code font", () => {
  it("draws the name of each font in that font", () => {
    const family = (name: string) => getComputedStyle(radio(name).element().closest("label")!);
    expect(family("JetBrains Mono").fontFamily).toMatch(/^"JetBrains Mono Variable"/);
    expect(family("System font").fontFamily).toMatch(/^ui-monospace/);
  });

  it("changes the sample at once", async () => {
    await expect.element(radio("JetBrains Mono")).toBeChecked();
    await userEvent.click(radio("System font"));
    expect(sampleStyle().fontFamily).toMatch(/^ui-monospace/);
    const largest = String(Math.max(...defaults.codeFont.sizesPx));
    await userEvent.selectOptions(page.getByRole("combobox", { name: /^Size/ }), largest);
    expect(sampleStyle().fontSize).toBe(`${largest}px`);
    expect(sampleStyle().fontVariantLigatures).toBe("none");
    await userEvent.click(page.getByRole("checkbox", { name: /^Join symbols/ }));
    expect(sampleStyle().fontVariantLigatures).toBe("normal");
  });

  it("adds a font from a file, says so, and removes it again", async () => {
    await add(await fontFile("JetBrains Mono Variable", "Evening.woff2"));
    await expect.poll(() => said("status")).toContain("Evening was added");
    await expect.element(radio("Evening")).toBeChecked();
    await userEvent.click(page.getByRole("button", { name: "Remove Evening" }));
    await expect.element(radio("Evening")).not.toBeInTheDocument();
    await expect.element(radio("JetBrains Mono")).toBeChecked();
    expect(page.getByRole("status").elements()).toEqual([]);
  });

  it("says why a file was not taken", async () => {
    await add(new File(["no font"], "notes.ttf"));
    await expect.poll(() => said("alert")).toContain("The font was not added");
    expect(said("alert")).toContain("notes is not a font that Mirno can read.");
  });
});
