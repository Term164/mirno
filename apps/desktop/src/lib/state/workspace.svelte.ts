import type {
  ArtifactId,
  ConnectionId,
  Grant,
  ProjectId,
  Proposal,
  Receipt,
  SavedQuery,
  ServiceError,
  ThreadId,
  ThreadSummary,
} from "@mirno/contracts";
import { Arrivals } from "./arrivals";
import { Latest } from "./latest";
import { TabSet } from "./tabs.svelte";

export function upsertById<T extends { id: string }>(list: readonly T[], item: T): T[] {
  const at = list.findIndex((existing) => existing.id === item.id);
  if (at < 0) return [...list, item];
  const next = [...list];
  next[at] = item;
  return next;
}

/**
 * Everything the window holds for one project. It stays as it is while another project is in front,
 * so text, results and running queries are still there on the way back, and an answer that arrives
 * late goes to the project it was asked for.
 */
export class Workspace {
  readonly projectId: ProjectId | null;
  readonly tabs = new TabSet();
  threads = $state.raw<ThreadSummary[]>([]);
  threadSearch = $state("");
  activeThreadId = $state<ThreadId | null>(null);
  saved = $state.raw<SavedQuery[]>([]);
  grants = $state.raw<Grant[]>([]);
  proposals = $state.raw<Proposal[]>([]);
  receipts = $state.raw<Receipt[]>([]);
  /** The message the person is writing. */
  message = $state("");
  /** A question of this project is on its way to the service. */
  sending = $state(false);
  /** Tabs that go along with the next message. */
  attachments = $state.raw<ArtifactId[]>([]);
  /** The connection the Explorer shows. `null` is the default one of the project. */
  exploredId = $state<ConnectionId | null>(null);
  loadError = $state.raw<ServiceError | null>(null);
  /** What events brought while a list was being fetched, for each list that events change. */
  readonly arrivals = {
    proposals: new Arrivals<Proposal>(),
    receipts: new Arrivals<Receipt>(),
    grants: new Arrivals<Grant>(),
    threads: new Arrivals<ThreadSummary>(),
  };
  /** Tabs the person closed. News about them does not open them again. */
  readonly closedTabs = new Set<ArtifactId>();
  /** The tabs with something in them that the person closed, the last one at the end. */
  reopenable = $state.raw<readonly ArtifactId[]>([]);
  /** Only the answer to the newest load of the project is shown. */
  readonly loads = new Latest();
  /** Only the answer to the newest thread search is shown. */
  readonly threadLoads = new Latest();

  constructor(projectId: ProjectId | null) {
    this.projectId = projectId;
  }
}
