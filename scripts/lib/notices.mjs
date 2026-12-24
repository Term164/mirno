// Writes the notices as one text. Packages with the same license text share it.

import { allowed } from "./spdx.mjs";
import { licenseOf, licenseTexts, needsSource } from "./license-rules.mjs";

const LINE = "=".repeat(80);
const THIN = "-".repeat(80);

const tidy = (text) =>
  text
    .replace(/^\uFEFF/, "")
    .replace(/\r\n?/g, "\n")
    .replace(/[ \t]+$/gm, "")
    .replace(/^\n+|\s+$/g, "");

/** Two copies of a text often differ only in where their lines break. */
const sameText = (text) => text.replace(/\s+/g, " ").toLowerCase();

/**
 * The texts to give with a package. Where MIT is one of the choices we take it, and then its text
 * is enough. The file has to say so in its name, otherwise every text is given.
 */
function chosenTexts(rules, item, stored) {
  const texts = licenseTexts(item);
  const notices = item.texts.filter((text) => text.notice);
  if (texts.length === 0)
    return [{ text: stored(rules.missingTexts[item.name]), notice: false }, ...notices];
  const mitAlone = allowed(licenseOf(rules, item), (name) => name === "MIT");
  const mit = texts.filter((text) => /mit/i.test(text.name));
  return [...(mitAlone && mit.length > 0 ? mit : texts), ...notices];
}

export function notices(rules, { crates, packages, stored }) {
  const parts = [
    ...rules.compiledIn.map((part) => ({
      ...part,
      texts: part.text ? [{ text: stored(part.text) }] : [],
    })),
    ...[...packages, ...crates].map((item) => ({
      name: item.name,
      version: item.version,
      license: licenseOf(rules, item),
      url: item.url,
      source: needsSource(rules, licenseOf(rules, item)) ? item.source : undefined,
      texts: chosenTexts(rules, item, stored),
    })),
  ];

  const list = parts.map(({ name, version, license, url, source }) =>
    [
      `${name} ${version}`,
      `  Licence: ${license}`,
      `  ${url}`,
      ...(source ? [`  Source code of this version, which we did not change: ${source}`] : []),
    ].join("\n"),
  );

  const shared = new Map();
  for (const { name, version, texts } of parts) {
    for (const { text } of texts) {
      const key = sameText(text);
      const entry = shared.get(key) ?? { text: tidy(text), users: new Set() };
      entry.users.add(`${name} ${version}`);
      shared.set(key, entry);
    }
  }
  const texts = [...shared.values()].map(
    ({ text, users }) => `${LINE}\n${[...users].join(", ")}\n${THIN}\n\n${text}`,
  );

  return `${[
    "Third-party notices",
    "Mirno contains the work of others. This file names each part, its licence and the text of that licence.\nIt covers macOS, Windows and Linux, so it also names parts that your system does not use.\nWhere a part offers a choice of licences that includes MIT, we use it under MIT.",
    list.join("\n\n"),
    texts.join("\n\n"),
  ].join("\n\n")}\n`;
}
