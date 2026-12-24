import type { ThreadId, ThreadSummary } from "@mirno/contracts";
import type { StateHost } from "./host";
import type { Ticket } from "./latest";
import type { ConversationStore } from "./conversation-store.svelte";
import { upsertById, type Workspace } from "./workspace.svelte";

type ListHost = Pick<StateHost, "client" | "workspace" | "shown" | "report">;

/** The threads of each project, their search, and what the person does to a thread. */
export class ThreadList {
  readonly #host: ListHost;
  readonly #store: ConversationStore;

  constructor(host: ListHost, store: ConversationStore) {
    this.#host = host;
    this.#store = store;
  }

  /** The project in front. */
  get items(): ThreadSummary[] {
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
    return this.items.find((t) => t.id === this.activeId) ?? null;
  }

  /** Fetches the list for a project. Only the answer to the newest request is shown. */
  async load(workspace: Workspace, wanted: Ticket = () => true): Promise<void> {
    const { projectId } = workspace;
    if (!projectId) return;
    const current = workspace.threadLoads.begin();
    const threads = await workspace.arrivals.threads.fetch(
      async () =>
        (
          await this.#host.client.request({
            kind: "listThreads",
            projectId,
            search: workspace.threadSearch.trim() || null,
          })
        ).threads,
    );
    if (current() && wanted()) workspace.threads = threads;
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
    // A search shows what the service says matches, so a thread is not added to its answer.
    if (workspace.threadSearch.trim() === "") workspace.arrivals.threads.arrived(thread);
  }

  async create(): Promise<ThreadSummary | null> {
    const { workspace } = this.#host;
    if (!workspace.projectId) return null;
    try {
      const response = await this.#host.client.request({
        kind: "createThread",
        projectId: workspace.projectId,
        title: null,
      });
      this.changed(response.thread);
      this.#store.conversation(response.thread.id).loaded = true;
      workspace.activeThreadId = response.thread.id;
      return response.thread;
    } catch (error) {
      this.#host.report(error);
      return null;
    }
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
      workspace.arrivals.threads.gone(threadId);
      this.#store.conversations.delete(threadId);
      if (workspace.activeThreadId === threadId) workspace.activeThreadId = null;
    } catch (error) {
      this.#host.report(error);
    }
  }
}
