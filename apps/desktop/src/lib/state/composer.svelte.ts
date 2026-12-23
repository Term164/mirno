import { toServiceError, type ArtifactId, type ServiceError } from "@mirno/contracts";
import type { ConversationStore } from "./conversation-store.svelte";
import type { StateHost } from "./host";
import type { ThreadList } from "./thread-list.svelte";
import { SummariesState } from "./summaries.svelte";
import type { Workspace } from "./workspace.svelte";

type ComposerHost = Pick<
  StateHost,
  "client" | "workspace" | "report" | "selectedProvider" | "selectedModel" | "promptConnection"
>;

/** The message the person is writing, the tabs that go along, and starting and stopping a turn. */
export class Composer {
  readonly #host: ComposerHost;
  readonly #list: ThreadList;
  readonly #store: ConversationStore;
  readonly summaries: SummariesState;
  text = $state("");
  sending = $state(false);
  error = $state.raw<ServiceError | null>(null);

  constructor(host: ComposerHost, list: ThreadList, store: ConversationStore) {
    this.#host = host;
    this.#list = list;
    this.#store = store;
    this.summaries = new SummariesState(host);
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
    const provider = this.#host.selectedProvider;
    const connection = this.#host.promptConnection;
    if (!provider || provider.status.kind !== "ready") {
      this.error = {
        code: "PROVIDER_UNAVAILABLE",
        message: "Choose a provider that is ready before sending.",
        nextAction: "openProviderSetup",
      };
      return;
    }
    if (!connection) {
      this.error = {
        code: "INVALID_REQUEST",
        message: "This project has no connection to ask about.",
      };
      return;
    }
    const { workspace } = this.#host;
    const { text: typed } = this;
    const { attachments } = workspace;
    this.sending = true;
    this.error = null;
    // The field is free for the next message at once. A message that was not sent comes back.
    this.text = "";
    workspace.attachments = [];
    try {
      const threadId = workspace.activeThreadId ?? (await this.#list.create())?.id;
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
      this.#store.conversation(threadId).addUserMessage(response.message);
    } catch (error) {
      this.#returnToComposer(workspace, typed, attachments);
      this.error = toServiceError(error);
    } finally {
      this.sending = false;
    }
  }

  #returnToComposer(workspace: Workspace, text: string, attachments: ArtifactId[]): void {
    this.text = this.text === "" ? text : `${text}\n${this.text}`;
    workspace.attachments = [...new Set([...attachments, ...workspace.attachments])];
  }

  async stop(): Promise<void> {
    const conversation = this.#store.active;
    const threadId = this.#list.activeId;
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
