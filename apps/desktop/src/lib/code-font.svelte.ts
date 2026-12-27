import { defaults } from "@mirno/contracts";
import { inert } from "@mirno/views/plain";
import { ownFontStore } from "./own-font-store";
import { flag, stored, text } from "./stored";

/** A font to choose. `family` is what the style sheet gets for it. */
export interface CodeFontOption {
  readonly id: string;
  readonly label: string;
  readonly family: string;
}

/** A font from a file. The Mac's web view gives the name of a `FontFace` in quotes, so it is kept. */
interface OwnFont {
  readonly family: string;
  readonly face: FontFace;
}

export type FontAdded = { added: string } | { refused: string };

const { sizePx, sizesPx, lineHeight, fromSystem, fileMaxBytes, nameMaxChars } = defaults.codeFont;

const SYSTEM = "var(--mirno-font-system-mono)";
const JETBRAINS = "var(--mirno-font-jetbrains)";
const USUAL: CodeFontOption = { id: "jetbrains", label: "JetBrains Mono", family: JETBRAINS };
const OWN = "own";

/** Every key starts like this, which is how another window knows what changed. */
const KEY = "mirno.codeFont";
const STORED = {
  chosen: text(KEY),
  size: stored(
    `${KEY}.size`,
    (raw) => sizesPx.find((size) => String(size) === raw) ?? sizePx,
    String,
  ),
  joinSymbols: flag(`${KEY}.joinSymbols`),
  ownName: text(`${KEY}.own`),
};

let pen: CanvasRenderingContext2D | null = null;
/** How wide a text is in a font, at a size where a small difference shows. */
function widthIn(family: string, letters: string): number {
  pen ??= document.createElement("canvas").getContext("2d");
  if (!pen) return 0;
  pen.font = `100px ${family}`;
  return pen.measureText(letters).width;
}

/** A font that is missing is drawn with the next one, so it is as wide as that. */
const isThere = (name: string) => widthIn(`"${name}", serif`, "miW0") !== widthIn("serif", "miW0");

function isFixedWidth(family: string): boolean {
  const [first = 0, ...others] = [..."iWm0.="].map((letter) => widthIn(`"${family}"`, letter));
  return others.every((width) => Math.abs(width - first) < 0.5);
}

const nameOf = (file: File) =>
  inert(file.name.replace(/\.\w+$/, "").replace(/-Regular$/i, "")).slice(0, nameMaxChars);

/** What SQL and other code is drawn with. A choice of this device, like the theme. */
class CodeFont {
  #chosen = $state(USUAL.id);
  sizePx = $state<number>(sizePx);
  /** Whether the editor draws != and >= as one symbol, where the font can. */
  joinSymbols = $state(false);
  /** The name of the font that a person added from a file, while there is one. */
  ownName = $state<string | null>(null);
  #own = $state.raw<OwnFont | null>(null);
  #ownAllowed = true;
  #added = 0;
  #listening = false;
  #ofSystem: readonly CodeFontOption[] | undefined;

  get options(): readonly CodeFontOption[] {
    this.#ofSystem ??= fromSystem
      .filter(isThere)
      .map((name) => ({ id: `system:${name}`, label: name, family: `"${name}", ${SYSTEM}` }));
    const options = [
      USUAL,
      { id: "system", label: "System font", family: SYSTEM },
      ...this.#ofSystem,
    ];
    if (this.ownName !== null && this.#own)
      options.push({
        id: OWN,
        label: this.ownName,
        family: `"${this.#own.family}", ${JETBRAINS}`,
      });
    return options;
  }

  get #option(): CodeFontOption {
    return this.options.find(({ id }) => id === this.#chosen) ?? USUAL;
  }

  /** The one that is used. It is the usual one when what was chosen is not there. */
  get chosen(): string {
    return this.#option.id;
  }

  /**
   * All but a font from a file counts at once. That one follows when it was read, and only in the
   * main window. The others show what a person compares letter by letter, such as a change to
   * approve or the fingerprint of a server, and a font can draw any letter as any other.
   */
  async load(surface: string | null = null): Promise<void> {
    this.#ownAllowed = surface === null;
    this.#read();
    this.#listen();
    await this.#loadOwn();
  }

  #read(): void {
    this.#chosen = STORED.chosen.read() ?? USUAL.id;
    this.sizePx = STORED.size.read();
    this.joinSymbols = STORED.joinSymbols.read();
    this.#apply();
  }

  async #loadOwn(): Promise<void> {
    const name = this.#ownAllowed ? STORED.ownName.read() : null;
    const data = name === null ? null : await ownFontStore.read().catch(() => null);
    const font = data && (await this.#open(data));
    this.#use(font ? name : null, font);
  }

  /** Follows a change that a person makes in another window of the app. */
  #listen(): void {
    if (this.#listening) return;
    this.#listening = true;
    addEventListener("storage", ({ key }) => {
      if (key !== null && !key.startsWith(KEY)) return;
      this.#read();
      if (key === null || key === STORED.ownName.key) void this.#loadOwn();
    });
  }

  #apply(): void {
    const { style } = document.documentElement;
    const set = (name: string, value: string | null) =>
      value === null ? style.removeProperty(name) : style.setProperty(name, value);
    const { id, family } = this.#option;
    const usualSize = this.sizePx === sizePx;
    set("--mirno-font-mono", id === USUAL.id ? null : family);
    // The main window has such places too. They have the class `mirno-exact`.
    set("--mirno-font-exact", id === USUAL.id || id === OWN ? null : family);
    set("--mirno-text-code", usualSize ? null : `${this.sizePx}px`);
    set("--mirno-leading-code", usualSize ? null : `${Math.round(this.sizePx * lineHeight)}px`);
    set("--mirno-code-ligatures", this.joinSymbols ? "normal" : null);
  }

  /** Gives null for a file that is not a font. A name of its own for each keeps two apart. */
  async #open(data: ArrayBuffer): Promise<OwnFont | null> {
    this.#added += 1;
    const family = `Mirno own code font ${this.#added}`;
    try {
      return { family, face: await new FontFace(family, data).load() };
    } catch {
      return null;
    }
  }

  #use(name: string | null, font: OwnFont | null): void {
    if (this.#own) document.fonts.delete(this.#own.face);
    if (font) document.fonts.add(font.face);
    this.#own = font;
    this.ownName = name;
    this.#apply();
  }

  choose(id: string): void {
    this.#chosen = id;
    STORED.chosen.write(id === USUAL.id ? null : id);
    this.#apply();
  }

  setSize(size: number): void {
    this.sizePx = size;
    STORED.size.write(size);
    this.#apply();
  }

  setJoinSymbols(on: boolean): void {
    this.joinSymbols = on;
    STORED.joinSymbols.write(on);
    this.#apply();
  }

  /** Takes a font from a file and chooses it. It replaces the one that was added before. */
  async addOwn(file: File): Promise<FontAdded> {
    // Asked of the file before any of it is read.
    if (file.size > fileMaxBytes)
      return { refused: `The file is larger than ${Math.floor(fileMaxBytes / 1024 ** 2)} MB.` };
    const name = nameOf(file);
    const data = await file.arrayBuffer().catch(() => null);
    const font = data && (await this.#open(data));
    if (!font)
      return {
        refused: `${name} is not a font that Mirno can read. Choose a TTF, OTF, WOFF or WOFF2 file.`,
      };
    document.fonts.add(font.face);
    if (!isFixedWidth(font.family)) {
      document.fonts.delete(font.face);
      return {
        refused: `The letters of ${name} differ in width. Code needs a font where all are the same.`,
      };
    }
    try {
      await ownFontStore.write(data);
    } catch {
      document.fonts.delete(font.face);
      return { refused: `${name} could not be kept on this device. There may be no room for it.` };
    }
    // Written after the file, because this tells the other windows to read it.
    STORED.ownName.write(name);
    this.#use(name, font);
    this.choose(OWN);
    return { added: name };
  }

  /** Removes the font from a file. Where it was chosen, the usual one takes its place. */
  async removeOwn(): Promise<void> {
    if (this.#chosen === OWN) this.choose(USUAL.id);
    STORED.ownName.write(null);
    this.#use(null, null);
    // What cannot be removed is not used again: without its name nothing reads it.
    await ownFontStore.remove().catch(() => undefined);
  }
}

export const codeFont = new CodeFont();
