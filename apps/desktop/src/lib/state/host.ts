import type { Connection, ConnectionId, MirnoClient, Project, ProjectId } from "@mirno/contracts";
import type { openSurfacePage } from "../surface-page";
import type { AccessState } from "./access.svelte";
import type { Ticket } from "./latest";
import type { ConnectionsState } from "./connections.svelte";
import type { ProgramsState } from "./programs.svelte";
import type { ProvidersState } from "./providers.svelte";
import type { ProposalsState } from "./proposals.svelte";
import type { QueryRunner } from "./query-runner.svelte";
import type { QueryTabs } from "./query-tabs.svelte";
import type { Tab } from "./tabs.svelte";
import type { ThreadsState } from "./threads.svelte";
import type { Workspace } from "./workspace.svelte";

/**
 * What the owners of window state may ask of the window. Each owner names the few members it
 * uses with `Pick`, so what it depends on is written where it is declared and a test can pass a
 * small stand-in.
 */
export interface StateHost {
  readonly client: MirnoClient;
  /** The project in front. */
  readonly workspace: Workspace;
  /** The workspace of a project, made when it is first asked for. */
  workspaceFor(projectId: ProjectId): Workspace;
  /** The workspace of a project that has been shown, or null. */
  shown(projectId: ProjectId): Workspace | null;
  /** The shown project a connection belongs to, or null. */
  workspaceOf(connectionId: ConnectionId): Workspace | null;
  /** The shown project that has this tab open, or null. */
  homeOf(tabId: string): Workspace | null;
  /** The tab with this id in any shown project. */
  findTab(tabId: string): Tab | undefined;
  /** Puts a shown project in front. */
  showWorkspace(workspace: Workspace): void;
  allWorkspaces(): IterableIterator<Workspace>;
  readonly project: Project | null;
  readonly projectConnections: Connection[];
  connection(id: ConnectionId | null | undefined): Connection | null;
  readonly providers: ProvidersState;
  /** The connection a prompt would read from. */
  readonly promptConnection: Connection | null;
  readonly linkUp: boolean;
  /** Shows a second window once the service agreed. False when the browser blocked it. */
  readonly pageOpener: typeof openSurfacePage;
  /** Shows a problem from an action where `place` says. `AppState.report` is the one place that decides. */
  report(error: unknown, place?: ErrorPlace): void;
  readonly connections: ConnectionsState;
  readonly threads: ThreadsState;
  readonly queries: QueryTabs;
  readonly runner: QueryRunner;
  readonly access: AccessState;
  readonly programs: ProgramsState;
  readonly proposals: ProposalsState;
}

/**
 * Where a problem from an action is shown. A new owner picks one on purpose.
 * - `rail`: inline in the project pane, for actions on projects, connections, threads and grants.
 * - `agent`: beside the composer, for what happens in the conversation.
 * Problems that belong to one tab stay with the tab: `QueryTab.runError` for a run, and
 * `EditorDocument.saveError` for saving text. Setup and program choices keep their own slots.
 */
export type ErrorPlace = "rail" | "agent";

/** Called after the answer to a list request came in, to drop an answer that was overtaken. */
export type StillWanted = Ticket;
