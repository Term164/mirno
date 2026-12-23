import type {
  AgentEvent,
  ArtifactId,
  ServiceError,
  ThreadId,
  ThreadSummary,
} from "@mirno/contracts";
import type { Conversation } from "./conversation.svelte";
import { Composer } from "./composer.svelte";
import { ConversationStore } from "./conversation-store.svelte";
import type { StateHost } from "./host";
import type { Ticket } from "./latest";
import { ThreadList } from "./thread-list.svelte";
import type { Workspace } from "./workspace.svelte";

type ThreadsHost = ConstructorParameters<typeof ConversationStore>[0] &
  ConstructorParameters<typeof ThreadList>[0] &
  ConstructorParameters<typeof Composer>[0] &
  Pick<StateHost, "client">;

/**
 * What the agent pane and the thread list use. Three parts own the work: the list of threads, the
 * conversations, and the composer. This class only joins them.
 */
export class ThreadsState {
  readonly store: ConversationStore;
  readonly threadList: ThreadList;
  readonly composer: Composer;

  constructor(host: ThreadsHost) {
    this.store = new ConversationStore(host);
    this.threadList = new ThreadList(host, this.store);
    this.composer = new Composer(host, this.threadList, this.store);
  }

  get summaries() {
    return this.composer.summaries;
  }

  get conversations(): ConversationStore["conversations"] {
    return this.store.conversations;
  }

  conversation(threadId: ThreadId): Conversation {
    return this.store.conversation(threadId);
  }

  get activeConversation(): Conversation | null {
    return this.store.active;
  }

  open(threadId: ThreadId): Promise<void> {
    return this.store.open(threadId);
  }

  reloadOpen(): Promise<unknown> {
    return this.store.reloadOpen();
  }

  handleAgent(event: AgentEvent): void {
    this.store.handleAgent(event);
  }

  get list(): ThreadSummary[] {
    return this.threadList.items;
  }

  get search(): string {
    return this.threadList.search;
  }

  set search(text: string) {
    this.threadList.search = text;
  }

  get activeId(): ThreadId | null {
    return this.threadList.activeId;
  }

  get active(): ThreadSummary | null {
    return this.threadList.active;
  }

  load(workspace: Workspace, wanted?: Ticket): Promise<void> {
    return this.threadList.load(workspace, wanted);
  }

  refresh(): Promise<void> {
    return this.threadList.refresh();
  }

  changed(thread: ThreadSummary): void {
    this.threadList.changed(thread);
  }

  newThread(): Promise<ThreadSummary | null> {
    return this.threadList.create();
  }

  rename(threadId: ThreadId, title: string): Promise<void> {
    return this.threadList.rename(threadId, title);
  }

  pin(threadId: ThreadId, pinned: boolean): Promise<void> {
    return this.threadList.pin(threadId, pinned);
  }

  delete(threadId: ThreadId): Promise<void> {
    return this.threadList.delete(threadId);
  }

  get attachments(): ArtifactId[] {
    return this.composer.attachments;
  }

  attach(artifactId: ArtifactId): void {
    this.composer.attach(artifactId);
  }

  detach(artifactId: ArtifactId): void {
    this.composer.detach(artifactId);
  }

  dropAttachments(workspace: Workspace, artifactIds: readonly ArtifactId[]): void {
    this.composer.dropAttachments(workspace, artifactIds);
  }

  get composerText(): string {
    return this.composer.text;
  }

  set composerText(text: string) {
    this.composer.text = text;
  }

  get sending(): boolean {
    return this.composer.sending;
  }

  get composerError(): ServiceError | null {
    return this.composer.error;
  }

  set composerError(error: ServiceError | null) {
    this.composer.error = error;
  }

  send(): Promise<void> {
    return this.composer.send();
  }

  stop(): Promise<void> {
    return this.composer.stop();
  }
}
