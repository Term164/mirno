import { formatElapsed } from "@mirno/views/plain";
import type { UiMessage } from "./state/conversation.svelte";

export interface Progress {
  /** "Running a query". */
  step: string;
  /** Whether that is a tool at work, and not only that something is still to come. */
  tool: boolean;
  /** How long the answer has taken. Not said in its first second, or while a person decides. */
  elapsed: string | null;
}

/** What an answer in the making says at its end. `waiting` is for a decision of the person. */
export function progressOf(message: UiMessage, waiting: boolean, now: number): Progress | null {
  if (!message.streaming) return null;
  if (waiting) return { step: "Waiting for your decision", tool: false, elapsed: null };
  const running = message.parts.findLast(
    (part) => part.kind === "tool" && part.activity.state === "running",
  );
  const passed = now - Date.parse(message.createdAt);
  const elapsed = passed >= 1000 ? formatElapsed(passed) : null;
  return running?.kind === "tool"
    ? { step: running.activity.summary, tool: true, elapsed }
    : { step: "Working", tool: false, elapsed };
}
