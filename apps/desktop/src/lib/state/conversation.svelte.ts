import {
  assertNever,
  type AccessRequest,
  type AgentEvent,
  type Message,
  type MessageId,
  type MessagePart,
  type ServiceError,
  type Target,
  type Thread,
  type ThreadId,
  type ToolActivity,
  type TurnId,
  type TurnOutcome,
} from "@mirno/contracts";

export type UiPart =
  | { kind: "text"; text: string }
  | { kind: "summary"; text: string }
  | { kind: "tool"; activity: ToolActivity }
  | { kind: "artifact"; artifactId: string; version: number | null; title: string }
  | { kind: "proposal"; proposalId: string; title: string }
  | Extract<MessagePart, { kind: "map" | "areaNames" }>
  | { kind: "access"; request: AccessRequest }
  | { kind: "notice"; text: string };

export interface UiMessage {
  id: MessageId;
  role: "user" | "agent";
  author: string | null;
  target: Target | null;
  parts: UiPart[];
  createdAt: string;
  streaming: boolean;
  outcome: TurnOutcome | null;
  error: ServiceError | null;
  turnId: TurnId | null;
}

function toUiPart(part: MessagePart): UiPart {
  if (part.kind === "access") return { kind: "access", request: part.request };
  return part;
}

export function fromMessage(message: Message): UiMessage {
  return {
    id: message.id,
    role: message.role,
    author: message.author,
    target: message.target,
    parts: message.parts.map(toUiPart),
    createdAt: message.createdAt,
    streaming: false,
    outcome: null,
    error: null,
    turnId: null,
  };
}

type TurnEvent = AgentEvent & { messageId: MessageId };

const hasMessage = (event: AgentEvent): event is TurnEvent =>
  "messageId" in event && event.messageId !== null;

/** One thread's messages, kept in the order the service sent events. */
export class Conversation {
  readonly threadId: ThreadId;
  messages = $state.raw<UiMessage[]>([]);
  loaded = $state(false);
  activeTurn = $state.raw<{ turnId: TurnId; messageId: MessageId } | null>(null);
  stopping = $state(false);
  /** An answer came that nobody has seen. Whatever shows the conversation takes it back. */
  unseen = $state(false);
  /** The names of the providers, for the author of an answer that just started. */
  readonly #providerName: (id: string) => string | null;
  /** How many changes of each message the loaded thread holds. A finished message holds all. */
  #held: ReadonlyMap<MessageId, number> = new Map();
  /** One list for each load on its way, with the events since it was asked for. */
  readonly #recordings = new Set<AgentEvent[]>();

  constructor(threadId: ThreadId, providerName: (id: string) => string | null) {
    this.threadId = threadId;
    this.#providerName = providerName;
  }

  get running(): boolean {
    return this.activeTurn !== null;
  }

  /**
   * Shows the thread as the service has it. Events that arrive while it is fetched are applied
   * again on top, and those the thread already holds are left out.
   */
  async load(fetch: () => Promise<Thread>): Promise<Thread> {
    const arrived: AgentEvent[] = [];
    const before = new Set(this.messages.map((m) => m.id));
    this.#recordings.add(arrived);
    try {
      const thread = await fetch();
      this.#show(thread, before);
      for (const event of arrived) this.#change(event);
      return thread;
    } finally {
      this.#recordings.delete(arrived);
    }
  }

  #show({ messages, activeTurn }: Thread, before: ReadonlySet<MessageId>): void {
    const known = new Map(this.messages.map((m) => [m.id, m]));
    const shown = messages.map((message): UiMessage => {
      const content = fromMessage(message);
      if (activeTurn?.messageId === message.id)
        return { ...content, streaming: true, turnId: activeTurn.turnId };
      // The text of an error is part of the stored message. That a person stopped it is not.
      const stopped = known.get(message.id)?.outcome === "stopped";
      return stopped ? { ...content, outcome: "stopped" } : content;
    });
    // A question sent while the thread was on its way. The answer to it comes with the events.
    const sent = this.messages.filter(
      (m) => m.role === "user" && !before.has(m.id) && !messages.some((s) => s.id === m.id),
    );
    this.#held = new Map(
      messages.map((m) => [
        m.id,
        activeTurn?.messageId === m.id ? activeTurn.change : Number.POSITIVE_INFINITY,
      ]),
    );
    if (activeTurn?.turnId !== this.activeTurn?.turnId) this.stopping = false;
    this.activeTurn = activeTurn && {
      turnId: activeTurn.turnId,
      messageId: activeTurn.messageId,
    };
    this.messages = [...shown, ...sent];
    this.loaded = true;
  }

  /** Whether the thread that was loaded last already has what this event says. */
  #isHeld(event: TurnEvent): boolean {
    const held = this.#held.get(event.messageId);
    if (held === undefined) return false;
    return held === Number.POSITIVE_INFINITY || ("change" in event && event.change <= held);
  }

  /** Adds a question, above its answer when that is already here. */
  addUserMessage(message: Message, answer?: MessageId): void {
    if (this.messages.some((m) => m.id === message.id)) return;
    const at = this.messages.findIndex((m) => m.id === answer);
    this.messages = this.messages.toSpliced(
      at < 0 ? this.messages.length : at,
      0,
      fromMessage(message),
    );
  }

  #ensure(messageId: MessageId): UiMessage {
    const existing = this.messages.find((m) => m.id === messageId);
    if (existing) return existing;
    const created: UiMessage = {
      id: messageId,
      role: "agent",
      author: null,
      target: null,
      parts: [],
      createdAt: new Date().toISOString(),
      streaming: true,
      outcome: null,
      error: null,
      turnId: null,
    };
    this.messages = [...this.messages, created];
    return created;
  }

  #replace(message: UiMessage, change: (copy: UiMessage) => void): void {
    const copy: UiMessage = { ...message, parts: [...message.parts] };
    change(copy);
    this.messages = this.messages.map((m) => (m.id === message.id ? copy : m));
  }

  apply(event: AgentEvent): void {
    for (const recording of this.#recordings) recording.push(event);
    this.#change(event);
  }

  #change(event: AgentEvent): void {
    if (hasMessage(event) && this.#isHeld(event)) {
      // A stored message has everything but this.
      if (event.kind === "turnFinished" && event.outcome === "stopped")
        this.#replace(this.#ensure(event.messageId), (m) => (m.outcome = "stopped"));
      return;
    }
    switch (event.kind) {
      case "turnStarted": {
        // The reply that also brings the question can still be on its way.
        this.addUserMessage(event.question, event.messageId);
        const message = this.#ensure(event.messageId);
        this.#replace(message, (m) => {
          m.turnId = event.turnId;
          m.streaming = true;
          m.author = this.#providerName(event.providerId) ?? m.author ?? event.providerId;
        });
        this.activeTurn = { turnId: event.turnId, messageId: event.messageId };
        this.stopping = false;
        break;
      }
      case "textDelta": {
        const message = this.#ensure(event.messageId);
        this.#replace(message, (m) => {
          const last = m.parts.at(-1);
          if (last?.kind === "text")
            m.parts[m.parts.length - 1] = { kind: "text", text: last.text + event.text };
          else m.parts.push({ kind: "text", text: event.text });
        });
        break;
      }
      case "tool": {
        const message = this.#ensure(event.messageId);
        this.#replace(message, (m) => {
          const at = m.parts.findIndex(
            (p) => p.kind === "tool" && p.activity.callId === event.activity.callId,
          );
          if (at >= 0) m.parts[at] = { kind: "tool", activity: event.activity };
          else m.parts.push({ kind: "tool", activity: event.activity });
        });
        break;
      }
      case "part": {
        const message = this.#ensure(event.messageId);
        this.#replace(message, (m) => {
          const part = toUiPart(event.part);
          const at = m.parts.findIndex((p) => samePart(p, part));
          if (at >= 0) m.parts[at] = part;
          else m.parts.push(part);
        });
        break;
      }
      case "accessRequested": {
        if (!event.messageId) break;
        const message = this.#ensure(event.messageId);
        this.#replace(message, (m) => {
          const part: UiPart = { kind: "access", request: event.request };
          const at = m.parts.findIndex(
            (p) => p.kind === "access" && p.request.id === event.request.id,
          );
          if (at >= 0) m.parts[at] = part;
          else m.parts.push(part);
        });
        break;
      }
      case "turnFinished": {
        const message = this.#ensure(event.messageId);
        this.#replace(message, (m) => {
          m.streaming = false;
          m.outcome = event.outcome;
          m.error = event.error;
          m.turnId = event.turnId;
        });
        if (this.activeTurn?.turnId === event.turnId) this.activeTurn = null;
        // The person who stopped it knows.
        if (event.outcome !== "stopped") this.unseen = true;
        this.stopping = false;
        break;
      }
      case "accessResolved":
        break;
      default:
        assertNever(event, "agent event");
    }
  }
}

function samePart(a: UiPart, b: UiPart): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "artifact" && b.kind === "artifact")
    return a.artifactId === b.artifactId && a.version === b.version;
  if (a.kind === "proposal" && b.kind === "proposal") return a.proposalId === b.proposalId;
  if (a.kind === "access" && b.kind === "access") return a.request.id === b.request.id;
  return false;
}
