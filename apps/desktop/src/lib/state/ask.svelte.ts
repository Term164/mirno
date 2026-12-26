import type {
  ArtifactId,
  ConnectionId,
  MessageId,
  ServiceError,
  Subject,
  ThreadId,
} from "@mirno/contracts";
import type { UiPart } from "./conversation.svelte";

/** A question asked with a button of a tab. Its answer is the message that follows it. */
export interface AskedQuestion {
  threadId: ThreadId;
  messageId: MessageId;
}

/** What a button beside something on screen sends to the agent. */
export interface TabQuestion {
  connectionId: ConnectionId;
  text: string;
  attachments?: ArtifactId[];
  about?: Subject;
}

/** One place in a tab where an agent can be asked, and what was last asked there. */
export class Ask {
  asked = $state.raw<AskedQuestion | null>(null);
  error = $state.raw<ServiceError | null>(null);

  /** `shows` is what was asked for: a result, or an explanation in words. */
  constructor(readonly shows: "result" | "words") {}

  /**
   * What the agent made of an answer that belongs beside the question: a drafted change, names for
   * the map, or the last result. An agent looks things up on its way, and that stays in the conversation.
   */
  made(parts: readonly UiPart[]): UiPart[] {
    const drafts = parts.filter((part) => part.kind === "proposal" || part.kind === "areaNames");
    if (drafts.length > 0 || this.shows === "words") return drafts;
    return parts.filter((part) => part.kind === "artifact").slice(-1);
  }

  /** Puts the answer away. It stays in its thread. */
  clear(): void {
    this.asked = null;
    this.error = null;
  }
}
