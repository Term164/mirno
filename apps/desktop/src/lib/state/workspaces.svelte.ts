import type { ConnectionId, ProjectId } from "@mirno/contracts";
import type { Tab } from "./tabs.svelte";
import { Workspace } from "./workspace.svelte";

/** Every project shown so far, and the one in front. */
export class WorkspaceRegistry {
  /** The project in front, with its tabs and lists. */
  front = $state.raw(new Workspace(null));
  readonly #all = new Map<ProjectId, Workspace>();
  readonly #projectOf: (connectionId: ConnectionId) => ProjectId | undefined;

  constructor(projectOf: (connectionId: ConnectionId) => ProjectId | undefined) {
    this.#projectOf = projectOf;
  }

  /** The workspace of a project, made when it is first shown. */
  of(projectId: ProjectId): Workspace {
    let workspace = this.#all.get(projectId);
    if (!workspace) {
      workspace = new Workspace(projectId);
      this.#all.set(projectId, workspace);
    }
    return workspace;
  }

  /** The workspace of a project, or null when it was never shown. */
  shown(projectId: ProjectId): Workspace | null {
    return this.#all.get(projectId) ?? null;
  }

  ofConnection(connectionId: ConnectionId): Workspace | null {
    const projectId = this.#projectOf(connectionId);
    return (projectId && this.#all.get(projectId)) || null;
  }

  /** The workspace that holds a tab. */
  homeOf(tabId: string): Workspace | null {
    for (const workspace of this.#all.values()) if (workspace.tabs.find(tabId)) return workspace;
    return null;
  }

  findTab(tabId: string): Tab | undefined {
    return this.homeOf(tabId)?.tabs.find(tabId);
  }

  all(): IterableIterator<Workspace> {
    return this.#all.values();
  }
}
