import { defaults, type Message, type SummaryDraft } from "@mirno/contracts";
import type { MemoryState } from "./state";

const LEFT_OUT = "Earlier questions are left out.";
const CUT = " [The rest is left out.]";
const BETWEEN = "\n\n";

const words = (message: Message): string =>
  message.parts
    .flatMap((p) => (p.kind === "text" && p.text.trim() ? [p.text.trim()] : []))
    .join("\n\n");

const hasAnswer = (message: Message): boolean =>
  words(message) !== "" || message.parts.some((p) => p.kind === "artifact");

const length = (text: string): number => [...text].length;

function shorten(text: string, most: number): string {
  return length(text) <= most ? text : [...text].slice(0, most - CUT.length).join("") + CUT;
}

/** The latest entries that fit. */
function fit(entries: readonly string[], most: number): string {
  if (length(entries.join(BETWEEN)) <= most) return entries.join(BETWEEN);
  if (entries.length === 1) return shorten(entries[0]!, most);
  let from = 1;
  const told = () => [LEFT_OUT, ...entries.slice(from)].join(BETWEEN);
  while (from < entries.length && length(told()) > most) from += 1;
  if (from < entries.length) return told();
  return shorten(`${LEFT_OUT}${BETWEEN}${entries.at(-1)!}`, most);
}

/** What the provider has not seen of a thread, in the words the service uses. */
export function draftSummary(
  state: MemoryState,
  threadId: string,
  providerId: string,
): SummaryDraft | null {
  const messages = state.messages.get(threadId) ?? [];
  let missed: { author: string; text: string }[] = [];
  messages.forEach((answered, at) => {
    const asked = messages[at - 1];
    if (asked?.role !== "user" || answered.role !== "agent") return;
    if (answered.providerId === providerId) {
      if (hasAnswer(answered) || asked.parts.some((p) => p.kind === "summary")) missed = [];
      return;
    }
    if (!hasAnswer(answered)) return;
    const author = answered.author ?? "";
    const queries = answered.parts.flatMap((part) => {
      if (part.kind !== "artifact" || part.version === null) return [];
      const artifact = state.artifacts.get(part.artifactId);
      const ran = artifact?.versions.find((v) => v.version === part.version);
      if (!artifact || !ran) return [];
      const { name } = state.connectionOf(artifact.target.connectionId);
      return [`\nQuery ${JSON.stringify(part.title)} on ${name}:\n${ran.sql.trim()}`];
    });
    missed.push({ author, text: `Question to ${author}: ${words(asked)}${queries.join("")}` });
  });
  if (missed.length === 0) return null;
  return {
    answeredBy: [...new Set(missed.map((m) => m.author))],
    text: fit(
      missed.map((m) => m.text),
      defaults.limits.agentSummaryMaxChars,
    ),
  };
}
