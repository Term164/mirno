/** The file of a font that the window's style sheets name, for tests that add a font from a file. */
export async function fontFile(family: string, name: string): Promise<File> {
  for (const sheet of document.styleSheets)
    for (const rule of sheet.cssRules) {
      if (!(rule instanceof CSSFontFaceRule)) continue;
      const { style } = rule;
      const range = style.getPropertyValue("unicode-range");
      const latin = range === "" || range.includes("U+0-FF");
      if (!style.getPropertyValue("font-family").includes(family) || !latin) continue;
      const address = /url\("?([^")]+)"?\)/.exec(style.getPropertyValue("src"))?.[1];
      if (!address) continue;
      const answer = await fetch(new URL(address, sheet.href ?? location.href));
      return new File([await answer.arrayBuffer()], name);
    }
  throw new Error(`No style sheet names ${family}.`);
}
