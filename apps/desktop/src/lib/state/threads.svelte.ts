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
  readonly conversations: ConversationStore;
  readonly list: ThreadList;
  readonly composer: Composer;

  constructor(host: ThreadsHost) {
    this.conversations = new ConversationStore(host);
    this.list = new ThreadList(host, this.conversations);
    this.composer = new Composer(host, this.list, this.conversations);
  }

  handleAgent(event: AgentEvent): void {
    this.conversations.handleAgent(event);
    if (event.kind === "turnFinished") this.composer.answered(event.threadId);
  }
}
