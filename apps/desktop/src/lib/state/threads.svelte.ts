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
}
