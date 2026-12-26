import "../app.css";
import { MirnoClient, defaults } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { codeFont } from "./code-font.svelte";
import { fixture } from "./testing/fixtures";
import { fontFile } from "./testing/font-files";
import { createMemoryTransport } from "./testing/memory-transport";

const root = document.documentElement;
const { sizePx, sizesPx, fileMaxBytes } = defaults.codeFont;
const largest = Math.max(...sizesPx);

/** What a line of SQL is drawn with. */
function drawn() {
  const line = document.createElement("code");
  line.style.cssText =
    "font: var(--mirno-text-code) / var(--mirno-leading-code) var(--mirno-font-mono)";
  document.body.append(line);
  const { fontFamily, fontSize, lineHeight } = getComputedStyle(line);
  line.remove();
  return { first: fontFamily.split(",")[0]!.replaceAll('"', ""), fontSize, lineHeight };
}
const fixed = (name = "Mine-Regular.woff2") => fontFile("JetBrains Mono Variable", name);
/** What another window of the app does when it changes a setting. */
const elsewhere = (key: string, value: string) => {
  localStorage.setItem(key, value);
  dispatchEvent(new StorageEvent("storage", { key, newValue: value }));
};

async function clean(): Promise<void> {
  await codeFont.removeOwn();
  localStorage.clear();
  await codeFont.load();
}
beforeEach(clean);
afterEach(clean);

describe("the code font", () => {
  it("is JetBrains Mono, which comes with Mirno, until another is chosen", async () => {
    expect(codeFont.chosen).toBe("jetbrains");
    expect(drawn()).toEqual({
      first: "JetBrains Mono Variable",
      fontSize: `${sizePx}px`,
      lineHeight: "21px",
    });
    const faces = await document.fonts.load('13px "JetBrains Mono Variable"');
    expect(faces.map((face) => face.status)).toEqual(["loaded"]);
    expect(root.style.getPropertyValue("--mirno-font-mono")).toBe("");
  });

  it("changes to the font of the system, and starts with it the next time", async () => {
    codeFont.choose("system");
    expect(drawn().first).toBe("ui-monospace");
    await codeFont.load();
    expect(codeFont.chosen).toBe("system");
    codeFont.choose("jetbrains");
    expect(drawn().first).toBe("JetBrains Mono Variable");
  });

  it("offers only fonts of the system that are there", () => {
    const { fromSystem } = defaults.codeFont;
    const offered = codeFont.options.filter(({ id }) => id.startsWith("system:"));
    expect(offered.length).toBeLessThan(fromSystem.length);
    for (const { id, label } of offered) {
      expect(fromSystem).toContain(label);
      codeFont.choose(id);
      expect(drawn().first).toBe(label);
    }
  });

  it.each(["gone", "system:Wingdings", 'system:x"; color: red', "own"])(
    "counts a stored choice that is not offered as the usual one: %s",
    async (stored) => {
      localStorage.setItem("mirno.codeFont", stored);
      await codeFont.load();
      expect(codeFont.chosen).toBe("jetbrains");
      expect(drawn().first).toBe("JetBrains Mono Variable");
    },
  );

  it("has a size, with the line height that goes with it", async () => {
    codeFont.setSize(largest);
    expect(drawn()).toMatchObject({
      fontSize: `${largest}px`,
      lineHeight: `${Math.round(largest * defaults.codeFont.lineHeight)}px`,
    });
    await codeFont.load();
    expect(codeFont.sizePx).toBe(largest);
    localStorage.setItem("mirno.codeFont.size", "900");
    await codeFont.load();
    expect(codeFont.sizePx).toBe(sizePx);
    expect(drawn().fontSize).toBe(`${sizePx}px`);
  });

  it("shows every character as it is written, unless a person wants symbols joined", async () => {
    const joined = () => getComputedStyle(root).getPropertyValue("--mirno-code-ligatures").trim();
    expect(joined()).toBe("none");
    expect(getComputedStyle(document.body).fontVariantLigatures).toBe("none");
    codeFont.setJoinSymbols(true);
    await codeFont.load();
    expect(joined()).toBe("normal");
    expect(getComputedStyle(document.body).fontVariantLigatures).toBe("none");
  });

  it("follows a change in another window", () => {
    elsewhere("mirno.codeFont", "system");
    expect(codeFont.chosen).toBe("system");
    elsewhere("mirno.codeFont.size", String(largest));
    expect(drawn()).toMatchObject({ first: "ui-monospace", fontSize: `${largest}px` });
  });
});

describe("a font from a file", () => {
  it("is added, chosen, kept for the next start and removed again", async () => {
    expect(await codeFont.addOwn(await fixed())).toEqual({ added: "Mine" });
    expect(codeFont.chosen).toBe("own");
    expect(codeFont.options.at(-1)).toMatchObject({ id: "own", label: "Mine" });
    expect(drawn().first).toMatch(/^Mirno own code font/);
    await codeFont.load();
    expect(codeFont.chosen).toBe("own");
    const { first } = drawn();
    expect([...document.fonts].filter((face) => face.family.includes(first))).toHaveLength(1);
    await codeFont.removeOwn();
    expect(codeFont.chosen).toBe("jetbrains");
    expect(drawn().first).toBe("JetBrains Mono Variable");
    expect(codeFont.options.some(({ id }) => id === "own")).toBe(false);
    await codeFont.load();
    expect(codeFont.ownName).toBeNull();
  });

  it("is used in the Mac's web view too, which puts quotes around the name of a font", async () => {
    const family = Object.getOwnPropertyDescriptor(FontFace.prototype, "family")!.get!;
    const quoted = vi.spyOn(FontFace.prototype, "family", "get").mockImplementation(function (
      this: FontFace,
    ) {
      return `"${String(family.call(this))}"`;
    });
    try {
      expect(await codeFont.addOwn(await fixed())).toEqual({ added: "Mine" });
      expect(drawn().first).toMatch(/^Mirno own code font/);
      expect(await codeFont.addOwn(await fontFile("Inter", "Inter.woff2"))).toHaveProperty(
        "refused",
      );
    } finally {
      quoted.mockRestore();
    }
  });

  it("takes the place of the one before", async () => {
    await codeFont.addOwn(await fixed("First.woff2"));
    await codeFont.addOwn(await fixed("Second.woff2"));
    expect(codeFont.options.filter(({ id }) => id === "own")).toMatchObject([{ label: "Second" }]);
  });

  it("is refused when it is not a font, is too large, or has letters of different widths", async () => {
    await codeFont.addOwn(await fixed());
    expect(await codeFont.addOwn(new File(["no font"], "notes.ttf"))).toEqual({
      refused: "notes is not a font that Mirno can read. Choose a TTF, OTF, WOFF or WOFF2 file.",
    });
    const large = new File([new Uint8Array(fileMaxBytes + 1)], "large.ttf");
    expect(await codeFont.addOwn(large)).toEqual({ refused: "The file is larger than 16 MB." });
    expect(await codeFont.addOwn(await fontFile("Inter", "Inter.woff2"))).toEqual({
      refused: "The letters of Inter differ in width. Code needs a font where all are the same.",
    });
    expect(codeFont.ownName).toBe("Mine");
    expect(drawn().first).toMatch(/^Mirno own code font/);
  });

  it.each(["review", "setup"])("is not used in the %s window", async (surface) => {
    await codeFont.addOwn(await fixed());
    await codeFont.load(surface);
    expect(codeFont.chosen).toBe("jetbrains");
    expect(drawn().first).toBe("JetBrains Mono Variable");
    expect(localStorage.getItem("mirno.codeFont")).toBe("own");
    await codeFont.load();
    expect(codeFont.chosen).toBe("own");
  });

  it("is not used in the main window where a person decides about a change", async () => {
    const { seed, open } = fixture("preview");
    const transport = createMemoryTransport(seed);
    await page.viewport(1440, 900);
    await render(App, {
      client: new MirnoClient(transport),
      transport,
      startupError: null,
      initial: open,
    });
    await page.getByRole("button", { name: "Proposed SQL" }).click();
    await codeFont.addOwn(await fixed());
    const fonts = (within: Element) =>
      [...within.querySelectorAll("*")].flatMap((element) => [
        getComputedStyle(element).fontFamily,
        ...[...(element.shadowRoot?.querySelectorAll("*") ?? [])].map(
          (inner) => getComputedStyle(inner).fontFamily,
        ),
      ]);
    const own = (font: string) => font.includes("Mirno own code font");
    const change = fonts(document.querySelector(".proposal")!);
    expect(change.some((font) => font.startsWith('"JetBrains Mono Variable"'))).toBe(true);
    expect(change.filter(own)).toEqual([]);
    expect(fonts(document.body).some(own)).toBe(true);
    codeFont.choose("system");
    expect(fonts(document.querySelector(".proposal")!).join()).toContain("ui-monospace");
  });

  it("gives way to the usual font when the file is gone", async () => {
    await codeFont.addOwn(await fixed());
    localStorage.setItem("mirno.codeFont.own", "Mine");
    indexedDB.deleteDatabase("mirno");
    await codeFont.load();
    expect(codeFont.chosen).toBe("jetbrains");
    expect(codeFont.ownName).toBeNull();
  });
});
