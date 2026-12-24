import type {
  ArtifactId,
  ConnectionId,
  MessageId,
  ServiceError,
  Subject,
  ThreadId,
} from "@mirno/contracts";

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

  /** Puts the answer away. It stays in its thread. */
  clear(): void {
    this.asked = null;
    this.error = null;
  }
}
