import { defaults } from "@mirno/contracts";
import { formatUtc } from "@mirno/views/plain";

const ISO = /\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})\b/g;

/** Service sentences may carry RFC 3339 times. People see them the way the rest of the app writes times. */
export function humanizeTimestamps(text: string): string {
  return text.replace(ISO, (match) => (Number.isNaN(Date.parse(match)) ? match : formatUtc(match)));
}

/** Sentences start with a capital letter. */
export function sentenceCase(text: string): string {
  const first = text.charAt(0);
  return first === first.toUpperCase() ? text : first.toUpperCase() + text.slice(1);
}

/** A name for a change a person wrote: its SQL on one line, cut to the length of a title. */
export function changeTitle(sql: string): string {
  const line = sql.trim().replace(/\s+/g, " ");
  const most = defaults.limits.threadTitleMaxChars;
  const letters = [...line];
  return letters.length > most ? `${letters.slice(0, most - 1).join("")}…` : line;
}

const LIST = new Intl.ListFormat("en", { type: "conjunction" });

/** "A", "A and B" or "A, B, and C". */
export const listOf = (names: readonly string[]): string => LIST.format(names);
