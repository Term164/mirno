import {
  toServiceError,
  type ArtifactId,
  type Connection,
  type Provider,
  type ServiceError,
  type Subject,
  type ThreadId,
} from "@mirno/contracts";
import { closedToAgents } from "../rules/agent-reads";
import { providerStatusText } from "../rules/provider";
import { SvelteSet } from "svelte/reactivity";
import type { UiPart } from "./conversation.svelte";
import type { ConversationStore } from "./conversation-store.svelte";
import type { StateHost } from "./host";
import type { ThreadList } from "./thread-list.svelte";
import { SummariesState } from "./summaries.svelte";
import type { Ask, AskedQuestion, TabQuestion } from "./ask.svelte";
import type { Workspace } from "./workspace.svelte";

type ComposerHost = Pick<
  StateHost,
  "client" | "workspace" | "report" | "providers" | "promptConnection" | "connection" | "queries"
>;

interface Way {
  provider: Provider;
  connection: Connection;
}

interface Question {
  threadId: ThreadId;
  text: string;
  summary: string | null;
  attachments: ArtifactId[];
  about?: Subject;
}

/** The message the person is writing, the tabs that go along, and starting and stopping a turn. */
export class Composer {
  readonly #host: ComposerHost;
  readonly #list: ThreadList;
  readonly #store: ConversationStore;
  readonly summaries: SummariesState;
  /** Threads that a button of a tab began. Their answers stand in that tab. */
  readonly #begunInTab = new SvelteSet<ThreadId>();
  /** The last question a tab asked in each thread, until its answer has ended. */
  readonly #open = new Map<ThreadId, { ask: Ask; asked: AskedQuestion }>();
  /** An earlier question that the field shows again, until it is changed or sent. */
  #recalled: { threadId: ThreadId; at: number; text: string } | null = null;
  error = $state.raw<ServiceError | null>(null);

  constructor(host: ComposerHost, list: ThreadList, store: ConversationStore) {
    this.#host = host;
    this.#list = list;
    this.#store = store;
    this.summaries = new SummariesState(host);
  }

  /** What the person is writing. Each project keeps its own. */
  get text(): string {
    return this.#host.workspace.message;
  }

  set text(text: string) {
    this.#host.workspace.message = text;
  }

  /**
   * Shows the question before, or the one after. Only in a field that is empty or still shows an
   * earlier question, so nothing that was written is lost. Returns whether it did something.
   */
  recall(direction: "before" | "after"): boolean {
    const { active } = this.#store;
    if (!active) return false;
    const recalled =
      this.#recalled?.threadId === active.threadId && this.#recalled.text === this.text
        ? this.#recalled
        : null;
    if (!recalled && (this.text !== "" || direction === "after")) return false;
    const asked = active.messages.flatMap((message) =>
      message.role === "user"
        ? [message.parts.flatMap((part) => (part.kind === "text" ? [part.text] : [])).join("\n")]
        : [],
    );
    const at = (recalled?.at ?? asked.length) + (direction === "before" ? -1 : 1);
    if (at < 0) return recalled !== null;
    const text = asked[at] ?? "";
    this.#recalled = text === "" ? null : { threadId: active.threadId, at, text };
    this.text = text;
    return true;
  }

  /** Whether a question of the project in front is on its way. */
  get sending(): boolean {
    return this.#host.workspace.sending;
  }

  /** Why a button beside something on screen cannot ask now, or null. */
  get wait(): string | null {
    const provider = this.#host.providers.selected;
    if (provider && provider.status.kind !== "ready")
      return `${provider.name}: ${providerStatusText(provider.status)}.`;
    if (this.#store.active?.running)
      return "The agent is still answering. Stop it or wait for it to finish.";
    return null;
  }

  /** Whether the thread in front is one the person talks in, rather than one a tab asked in. */
  get inConversation(): boolean {
    const { active } = this.#store;
    return active !== null && !this.#begunInTab.has(active.threadId);
  }

  /** Tabs that go along with the next message. */
  get attachments(): ArtifactId[] {
    return this.#host.workspace.attachments;
  }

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

  async send(): Promise<void> {
    const text = this.text.trim();
    if (text === "" || this.sending) return;
    const way = this.#wayTo(this.#host.promptConnection);
    if ("code" in way) {
      this.error = way;
      return;
    }
    const { workspace } = this.#host;
    const { message: typed, attachments } = workspace;
    workspace.sending = true;
    this.error = null;
    // The field is free for the next message at once. A message that was not sent comes back.
    workspace.message = "";
    workspace.attachments = [];
    try {
      const threadId = await this.#threadFor(workspace);
      if (!threadId) {
        this.#returnToComposer(workspace, typed, attachments);
        return;
      }
      const summary = this.summaries.offer(threadId, way.provider.id)?.text ?? null;
      await this.#deliver(way, { threadId, text, summary, attachments });
      this.summaries.sent(threadId, way.provider.id);
      this.#begunInTab.delete(threadId);
    } catch (error) {
      this.#returnToComposer(workspace, typed, attachments);
      this.error = toServiceError(error);
    } finally {
      workspace.sending = false;
    }
  }

  /**
   * Asks with a button beside something on screen. What the person is writing stays as it is, and
   * a summary they have not looked at does not go along.
   */
  async askAbout(ask: Ask, question: TabQuestion): Promise<void> {
    if (this.sending) return;
    ask.error = null;
    const { connectionId, attachments = [], ...rest } = question;
    const way = this.#wayTo(this.#host.connection(connectionId));
    if ("code" in way) {
      ask.error = way;
      return;
    }
    const { workspace } = this.#host;
    workspace.sending = true;
    try {
      const begins = workspace.activeThreadId === null;
      const threadId = await this.#threadFor(workspace);
      if (!threadId) return;
      if (begins) this.#begunInTab.add(threadId);
      const asked = await this.#deliver(way, { threadId, summary: null, attachments, ...rest });
      ask.asked = asked;
      this.#open.set(threadId, { ask, asked });
      this.answered(threadId);
    } catch (error) {
      ask.error = toServiceError(error);
    } finally {
      workspace.sending = false;
    }
  }

  /**
   * After an answer to a tab, puts away the tabs of what the agent only looked up, unless the
   * person looked at them. The conversation can open them again.
   */
  answered(threadId: ThreadId): void {
    const open = this.#open.get(threadId);
    const answer = this.#store.answerTo(open?.asked ?? null);
    if (!open || !answer || answer.streaming) return;
    this.#open.delete(threadId);
    const results = (parts: readonly UiPart[]) =>
      new Set(parts.flatMap((part) => (part.kind === "artifact" ? [part.artifactId] : [])));
    const kept = results(open.ask.made(answer.parts));
    const { queries } = this.#host;
    for (const id of results(answer.parts)) {
      const tab = kept.has(id) ? undefined : queries.all().find((t) => t.artifactId === id);
      if (tab?.unseen) void queries.closeTab(tab.id, "app");
    }
  }

  /** Who answers and from where, or what is missing. */
  #wayTo(connection: Connection | null): Way | ServiceError {
    const provider = this.#host.providers.selected;
    if (!provider || provider.status.kind !== "ready")
      return {
        code: "PROVIDER_UNAVAILABLE",
        message: "Choose a provider that is ready before sending.",
        nextAction: "openProviderSetup",
      };
    if (!connection)
      return {
        code: "INVALID_REQUEST",
        message: "This project has no connection to ask about.",
      };
    if (connection.agentReads === "never") return closedToAgents(connection);
    return { provider, connection };
  }

  async #threadFor(workspace: Workspace): Promise<ThreadId | null> {
    return workspace.activeThreadId ?? (await this.#list.create())?.id ?? null;
  }

  async #deliver({ provider, connection }: Way, question: Question): Promise<AskedQuestion> {
    const { message } = await this.#host.client.request({
      kind: "sendPrompt",
      connectionId: connection.id,
      providerId: provider.id,
      model: this.#host.providers.model?.id ?? null,
      effort: this.#host.providers.effort,
      ...question,
    });
    this.#store.conversation(question.threadId).addUserMessage(message);
    return { threadId: question.threadId, messageId: message.id };
  }

  #returnToComposer(workspace: Workspace, text: string, attachments: ArtifactId[]): void {
    workspace.message = workspace.message === "" ? text : `${text}\n${workspace.message}`;
    workspace.attachments = [...new Set([...attachments, ...workspace.attachments])];
  }

  /** Stops the answer in a thread, the one in front unless another is named. */
  async stop(threadId: ThreadId | null = this.#list.activeId): Promise<void> {
    const conversation = threadId ? this.#store.conversations.get(threadId) : null;
    if (!conversation || !threadId) return;
    conversation.stopping = true;
    try {
      await this.#host.client.request({ kind: "stopTurn", threadId });
    } catch (error) {
      conversation.stopping = false;
      this.error = toServiceError(error);
    }
  }
}
