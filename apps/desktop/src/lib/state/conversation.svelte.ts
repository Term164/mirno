import type {
  AccessDecision,
  AccessRequest,
  AccessRequestId,
  AgentEvent,
  Message,
  MessageId,
  MessagePart,
  ServiceError,
  Target,
  ThreadId,
  ToolActivity,
  TurnId,
  TurnOutcome,
} from "@mirno/contracts";

export type UiPart =
  | { kind: "text"; text: string }
  | { kind: "tool"; activity: ToolActivity }
  | { kind: "artifact"; artifactId: string; version: number | null; title: string }
  | { kind: "proposal"; proposalId: string; title: string }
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

export interface AccessCardState {
  request: AccessRequest;
  decision: AccessDecision;
  /** Allow was pressed and the service is waiting for the person to confirm natively. */
  confirming: boolean;
  /** Last failure from the service, shown on the card. */
  error: ServiceError | null;
  threadId: ThreadId | null;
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

/** One thread's messages, kept in the order the service sent events. */
export class Conversation {
  readonly threadId: ThreadId;
  messages = $state.raw<UiMessage[]>([]);
  loaded = $state(false);
  activeTurn = $state.raw<{ turnId: TurnId; messageId: MessageId } | null>(null);
  stopping = $state(false);

  constructor(threadId: ThreadId) {
    this.threadId = threadId;
  }

  get running(): boolean {
    return this.activeTurn !== null;
  }

  /** Server messages replace stored ones. Messages still streaming in this window are kept. */
  load(messages: readonly Message[]): void {
    const live = new Map(this.messages.filter((m) => m.streaming).map((m) => [m.id, m]));
    const merged = messages.map((m) => live.get(m.id) ?? fromMessage(m));
    for (const [id, message] of live) if (!messages.some((m) => m.id === id)) merged.push(message);
    this.messages = merged;
    this.loaded = true;
  }

  addUserMessage(message: Message): void {
    if (this.messages.some((m) => m.id === message.id)) return;
    this.messages = [...this.messages, fromMessage(message)];
  }

  #ensure(messageId: MessageId, fallback?: Partial<UiMessage>): UiMessage {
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
      ...fallback,
    };
    this.messages = [...this.messages, created];
    return created;
  }

  #replace(message: UiMessage, change: (copy: UiMessage) => void): void {
    const copy: UiMessage = { ...message, parts: [...message.parts] };
    change(copy);
    this.messages = this.messages.map((m) => (m.id === message.id ? copy : m));
  }

  apply(event: AgentEvent, providerName: (id: string) => string | null): void {
    switch (event.kind) {
      case "turnStarted": {
        const message = this.#ensure(event.messageId);
        this.#replace(message, (m) => {
          m.turnId = event.turnId;
          m.streaming = true;
          m.author = providerName(event.providerId) ?? m.author ?? event.providerId;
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
        this.stopping = false;
        break;
      }
      case "accessResolved":
        break;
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

/** Access cards for every thread, with the decision each one has reached. */
export class AccessCards {
  cards = $state.raw<AccessCardState[]>([]);

  /** Decisions that arrived before their request. */
  readonly #early = new Map<AccessRequestId, AccessDecision>();

  requested(
    request: AccessRequest,
    threadId: ThreadId | null,
    decision: AccessDecision = "pending",
  ): void {
    const known = this.#early.get(request.id);
    this.#early.delete(request.id);
    const existing = this.cards.find((c) => c.request.id === request.id);
    if (existing) return;
    this.cards = [
      ...this.cards,
      { request, decision: known ?? decision, confirming: false, error: null, threadId },
    ];
  }

  /** Only an AccessResolved event, or a cancelled confirmation, ends the waiting state. */
  resolved(requestId: AccessRequestId, decision: AccessDecision): void {
    if (!this.cards.some((c) => c.request.id === requestId)) {
      this.#early.set(requestId, decision);
      return;
    }
    this.cards = this.cards.map((c) =>
      c.request.id === requestId ? { ...c, decision, confirming: false, error: null } : c,
    );
  }

  setConfirming(requestId: AccessRequestId, confirming: boolean): void {
    this.cards = this.cards.map((c) =>
      c.request.id === requestId ? { ...c, confirming, error: null } : c,
    );
  }

  fail(requestId: AccessRequestId, error: ServiceError): void {
    this.cards = this.cards.map((c) =>
      c.request.id === requestId ? { ...c, confirming: false, error } : c,
    );
  }

  get(requestId: AccessRequestId): AccessCardState | undefined {
    return this.cards.find((c) => c.request.id === requestId);
  }
}
