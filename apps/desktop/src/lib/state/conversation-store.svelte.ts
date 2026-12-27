import { assertNever, type AgentEvent, type Thread, type ThreadId } from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import { announcer } from "../announce.svelte";
import { Conversation, type UiMessage, type UiPart } from "./conversation.svelte";
import type { StateHost } from "./host";
import type { AskedQuestion } from "./ask.svelte";

type StoreHost = Pick<
  StateHost,
  "client" | "workspace" | "report" | "providers" | "access" | "queries"
>;

/** The conversation of every thread this window has seen, and where the agent's events go. */
export class ConversationStore {
  readonly #host: StoreHost;
  readonly conversations = new SvelteMap<ThreadId, Conversation>();

  constructor(host: StoreHost) {
    this.#host = host;
  }

  get active(): Conversation | null {
    const id = this.#host.workspace.activeThreadId;
    return id ? (this.conversations.get(id) ?? null) : null;
  }

  conversation(threadId: ThreadId): Conversation {
    let conversation = this.conversations.get(threadId);
    if (!conversation) {
      conversation = new Conversation(
        threadId,
        (id) => this.#host.providers.find(id)?.name ?? null,
      );
      this.conversations.set(threadId, conversation);
    }
    return conversation;
  }

  /** The answer to a question asked with a button of a tab, once it has begun. */
  answerTo(asked: AskedQuestion | null): UiMessage | null {
    const messages = asked && this.conversations.get(asked.threadId)?.messages;
    if (!messages) return null;
    const at = messages.findIndex((m) => m.id === asked.messageId);
    const next = at < 0 ? undefined : messages[at + 1];
    return next?.role === "agent" ? next : null;
  }

  /** What of an answer the tab in front shows. Beside it, the conversation does not show it again. */
  madeInFront(): UiPart[] {
    const ask = this.#host.workspace.tabs.active?.askInFront();
    return ask?.made(this.answerTo(ask.asked)?.parts ?? []) ?? [];
  }

  /** Shows a thread, and fetches it and the tabs it made when this window has not seen it. */
  async open(threadId: ThreadId): Promise<void> {
    const { workspace } = this.#host;
    workspace.activeThreadId = threadId;
    const conversation = this.conversation(threadId);
    if (conversation.loaded) return;
    try {
      const thread = await this.#fetch(conversation);
      for (const artifactId of thread.artifactIds) {
        if (workspace.tabs.find(artifactId)) continue;
        try {
          const found = await this.#host.client.request({ kind: "openArtifact", artifactId });
          this.#host.queries.openArtifact(workspace, found.artifact, false);
        } catch {
          // An artifact that cannot be fetched stays reachable from its message link.
        }
      }
    } catch (error) {
      this.#host.report(error, "agent");
    }
  }

  #showAccessCards(thread: Thread): void {
    const { access } = this.#host;
    for (const message of thread.messages) {
      for (const part of message.parts) {
        if (part.kind !== "access") continue;
        access.requested(part.request, thread.summary.id, part.decision);
        if (part.decision !== "pending") access.resolved(part.request.id, part.decision);
      }
    }
  }

  async #fetch(conversation: Conversation): Promise<Thread> {
    const { threadId } = conversation;
    const thread = await conversation.load(
      async () => (await this.#host.client.request({ kind: "getThread", threadId })).thread,
    );
    this.#showAccessCards(thread);
    return thread;
  }

  /**
   * After the link to the service came back, every conversation this window holds is fetched
   * again. Returns the first failure, if any.
   */
  async reloadOpen(): Promise<unknown> {
    const open = [...this.conversations.values()].filter((c) => c.loaded);
    const results = await Promise.allSettled(open.map((c) => this.#fetch(c)));
    return results.find((r): r is PromiseRejectedResult => r.status === "rejected")?.reason ?? null;
  }

  handleAgent(event: AgentEvent): void {
    switch (event.kind) {
      case "accessRequested":
        this.#host.access.requested(event.request, event.threadId);
        if (event.threadId) this.conversation(event.threadId).apply(event);
        return;
      case "accessResolved":
        this.#host.access.resolved(event.requestId, event.decision);
        return;
      case "turnStarted":
      case "textDelta":
      case "tool":
      case "part":
        this.conversation(event.threadId).apply(event);
        return;
      case "turnFinished":
        this.conversation(event.threadId).apply(event);
        if (event.outcome === "failed" && event.error) {
          announcer.say(event.error.message, "assertive");
        }
        return;
      default:
        assertNever(event, "agent event");
    }
  }
}
