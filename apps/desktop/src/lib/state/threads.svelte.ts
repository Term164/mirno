import {
  assertNever,
  toServiceError,
  type AgentEvent,
  type ArtifactId,
  type ServiceError,
  type Thread,
  type ThreadId,
  type ThreadSummary,
} from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import { announcer } from "../announce.svelte";
import { Conversation } from "./conversation.svelte";
import type { StateHost } from "./host";
import type { Ticket } from "./latest";
import { SummariesState } from "./summaries.svelte";
import { upsertById, type Workspace } from "./workspace.svelte";

type ThreadsHost = Pick<
  StateHost,
  | "client"
  | "workspace"
  | "shown"
  | "report"
  | "provider"
  | "selectedProvider"
  | "selectedModel"
  | "promptConnection"
  | "access"
  | "queries"
>;

/**
 * The threads of each project, the conversation in every thread this window has seen, and the
 * composer that starts the next turn.
 */
export class ThreadsState {
  readonly #host: ThreadsHost;
  readonly summaries: SummariesState;
  readonly conversations = new SvelteMap<ThreadId, Conversation>();
  composerText = $state("");
  sending = $state(false);
  composerError = $state.raw<ServiceError | null>(null);

  constructor(host: ThreadsHost) {
    this.#host = host;
    this.summaries = new SummariesState(host);
  }

  /* ---------- the project in front ---------- */

  get list(): ThreadSummary[] {
    return this.#host.workspace.threads;
  }

  get search(): string {
    return this.#host.workspace.threadSearch;
  }

  set search(text: string) {
    this.#host.workspace.threadSearch = text;
  }

  get activeId(): ThreadId | null {
    return this.#host.workspace.activeThreadId;
  }

  get active(): ThreadSummary | null {
    return this.list.find((t) => t.id === this.activeId) ?? null;
  }

  get activeConversation(): Conversation | null {
    return this.activeId ? (this.conversations.get(this.activeId) ?? null) : null;
  }

  /** Tabs that go along with the next message. */
  get attachments(): ArtifactId[] {
    return this.#host.workspace.attachments;
  }

  conversation(threadId: ThreadId): Conversation {
    let conversation = this.conversations.get(threadId);
    if (!conversation) {
      conversation = new Conversation(threadId, (id) => this.#host.provider(id)?.name ?? null);
      this.conversations.set(threadId, conversation);
    }
    return conversation;
  }

  /* ---------- the list ---------- */

  /** Fetches the list for a project. Only the answer to the newest request is shown. */
  async load(workspace: Workspace, wanted: Ticket = () => true): Promise<void> {
    const { projectId } = workspace;
    if (!projectId) return;
    const current = workspace.threadLoads.begin();
    const response = await this.#host.client.request({
      kind: "listThreads",
      projectId,
      search: workspace.threadSearch.trim() || null,
    });
    if (current() && wanted()) workspace.threads = response.threads;
  }

  async refresh(): Promise<void> {
    try {
      await this.load(this.#host.workspace);
    } catch (error) {
      this.#host.report(error);
    }
  }

  /** A thread was made or changed. A thread of a project that was never shown is ignored. */
  changed(thread: ThreadSummary): void {
    const workspace = this.#host.shown(thread.projectId);
    if (!workspace) return;
    const listed = workspace.threads.some((t) => t.id === thread.id);
    // Only the service knows whether a thread matches the search.
    if (!listed && workspace.threadSearch.trim() !== "") {
      this.load(workspace).catch(() => undefined);
      return;
    }
    workspace.threads = upsertById(workspace.threads, thread);
  }

  async newThread(): Promise<ThreadSummary | null> {
    const { workspace } = this.#host;
    if (!workspace.projectId) return null;
    try {
      const response = await this.#host.client.request({
        kind: "createThread",
        projectId: workspace.projectId,
        title: null,
      });
      this.changed(response.thread);
      this.conversation(response.thread.id).loaded = true;
      workspace.activeThreadId = response.thread.id;
      return response.thread;
    } catch (error) {
      this.#host.report(error);
      return null;
    }
  }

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
          const found = await this.#host.client.request({ kind: "getArtifact", artifactId });
          this.#host.queries.openArtifact(workspace, found.artifact, false);
        } catch {
          // An artifact that cannot be fetched stays reachable from its message link.
        }
      }
    } catch (error) {
      this.#host.report(error);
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

  async rename(threadId: ThreadId, title: string): Promise<void> {
    const trimmed = title.trim();
    if (trimmed === "") return;
    await this.#update(threadId, trimmed, null);
  }

  async pin(threadId: ThreadId, pinned: boolean): Promise<void> {
    await this.#update(threadId, null, pinned);
  }

  async #update(threadId: ThreadId, title: string | null, pinned: boolean | null): Promise<void> {
    try {
      const response = await this.#host.client.request({
        kind: "updateThread",
        threadId,
        title,
        pinned,
      });
      this.changed(response.thread);
    } catch (error) {
      this.#host.report(error);
    }
  }

  async delete(threadId: ThreadId): Promise<void> {
    const { workspace } = this.#host;
    try {
      await this.#host.client.request({ kind: "deleteThread", threadId });
      workspace.threads = workspace.threads.filter((t) => t.id !== threadId);
      this.conversations.delete(threadId);
      if (workspace.activeThreadId === threadId) workspace.activeThreadId = null;
    } catch (error) {
      this.#host.report(error);
    }
  }

  /* ---------- attachments ---------- */

  attach(artifactId: ArtifactId): void {
    const { workspace } = this.#host;
    if (!workspace.attachments.includes(artifactId))
      workspace.attachments = [...workspace.attachments, artifactId];
  }

  detach(artifactId: ArtifactId): void {
    const { workspace } = this.#host;
    workspace.attachments = workspace.attachments.filter((id) => id !== artifactId);
  }

  /** The tabs are gone, so they cannot go along with the next message. */
  dropAttachments(workspace: Workspace, artifactIds: readonly ArtifactId[]): void {
    workspace.attachments = workspace.attachments.filter((a) => !artifactIds.includes(a));
  }

  /* ---------- the composer ---------- */

  async send(): Promise<void> {
    const text = this.composerText.trim();
    if (text === "" || this.sending) return;
    const provider = this.#host.selectedProvider;
    const connection = this.#host.promptConnection;
    if (!provider || provider.status.kind !== "ready") {
      this.composerError = {
        code: "PROVIDER_UNAVAILABLE",
        message: "Choose a provider that is ready before sending.",
        nextAction: "openProviderSetup",
      };
      return;
    }
    if (!connection) {
      this.composerError = {
        code: "INVALID_REQUEST",
        message: "This project has no connection to ask about.",
      };
      return;
    }
    const { workspace } = this.#host;
    const { composerText: typed } = this;
    const { attachments } = workspace;
    this.sending = true;
    this.composerError = null;
    // The field is free for the next message at once. A message that was not sent comes back.
    this.composerText = "";
    workspace.attachments = [];
    try {
      const threadId = workspace.activeThreadId ?? (await this.newThread())?.id;
      if (!threadId) {
        this.#returnToComposer(workspace, typed, attachments);
        return;
      }
      const response = await this.#host.client.request({
        kind: "sendPrompt",
        threadId,
        connectionId: connection.id,
        providerId: provider.id,
        model: this.#host.selectedModel,
        text,
        summary: this.summaries.offer(threadId, provider.id)?.text ?? null,
        attachments,
      });
      this.summaries.sent(threadId, provider.id);
      this.conversation(threadId).addUserMessage(response.message);
    } catch (error) {
      this.#returnToComposer(workspace, typed, attachments);
      this.composerError = toServiceError(error);
    } finally {
      this.sending = false;
    }
  }

  #returnToComposer(workspace: Workspace, text: string, attachments: ArtifactId[]): void {
    this.composerText = this.composerText === "" ? text : `${text}\n${this.composerText}`;
    workspace.attachments = [...new Set([...attachments, ...workspace.attachments])];
  }

  async stop(): Promise<void> {
    const conversation = this.activeConversation;
    const threadId = this.activeId;
    if (!conversation || !threadId) return;
    conversation.stopping = true;
    try {
      await this.#host.client.request({ kind: "stopTurn", threadId });
    } catch (error) {
      conversation.stopping = false;
      this.composerError = toServiceError(error);
    }
  }

  /* ---------- events ---------- */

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
