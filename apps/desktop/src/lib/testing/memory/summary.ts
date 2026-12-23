import { defaults, type Message, type SummaryDraft } from "@mirno/contracts";
import type { MemoryState } from "./state";

const LEFT_OUT = "Earlier questions are left out.";

const words = (message: Message): string =>
  message.parts
    .flatMap((p) => (p.kind === "text" && p.text.trim() ? [p.text.trim()] : []))
    .join("\n\n");

const hasAnswer = (message: Message): boolean =>
  words(message) !== "" || message.parts.some((p) => p.kind === "artifact");

/** What `provider` has not seen of a thread, in the words the service uses. */
export function draftSummary(
  state: MemoryState,
  threadId: string,
  provider: string,
): SummaryDraft | null {
  const messages = state.messages.get(threadId) ?? [];
  let missed: { author: string; text: string }[] = [];
  messages.forEach((answered, at) => {
    const asked = messages[at - 1];
    if (asked?.role !== "user" || answered.role !== "agent") return;
    if (answered.author === provider) {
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
  const kept = missed.map((m) => m.text);
  const whole = kept.length;
  const text = () => (kept.length < whole ? [LEFT_OUT, ...kept] : kept).join("\n\n");
  while (kept.length > 1 && text().length > defaults.limits.agentSummaryMaxChars) kept.shift();
  return {
    answeredBy: [...new Set(missed.map((m) => m.author))],
    text: text().slice(0, defaults.limits.agentSummaryMaxChars),
  };
}
