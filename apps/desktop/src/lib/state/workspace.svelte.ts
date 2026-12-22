import type {
  ArtifactId,
  Grant,
  ProjectId,
  Proposal,
  Receipt,
  SavedQuery,
  ServiceError,
  ThreadId,
  ThreadSummary,
} from "@mirno/contracts";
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
  /** Tabs that go along with the next message. */
  attachments = $state.raw<ArtifactId[]>([]);
  loadError = $state.raw<ServiceError | null>(null);
  /** Tabs the person closed. News about them does not open them again. */
  readonly closedTabs = new Set<ArtifactId>();
  /** Count requests, so only the answer to the newest one is shown. */
  loads = 0;
  threadLoads = 0;

  constructor(projectId: ProjectId | null) {
    this.projectId = projectId;
  }
}
