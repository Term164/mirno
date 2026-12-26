import {
  defaults,
  toServiceError,
  type AreaName,
  type Artifact,
  type ArtifactId,
  type ArtifactVersion,
  type Connection,
  type ConnectionId,
  type SavedQuery,
  type TableRef,
  type ThreadId,
} from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import { EditorDocument } from "./editor.svelte";
import type { StateHost, StillWanted } from "./host";
import { canBeAsked } from "../rules/provider";
import type { Area } from "../map/areas";
import { tableKey } from "../sql";
import type { QueryRunner } from "./query-runner.svelte";
import { MapTab, QueryTab, SchemaTab, connectionForNewTab } from "./tabs.svelte";
import { upsertById, type Workspace } from "./workspace.svelte";

type QueryTabsHost = Pick<
  StateHost,
  | "client"
  | "workspace"
  | "workspaceFor"
  | "workspaceOf"
  | "homeOf"
  | "allWorkspaces"
  | "findTab"
  | "showWorkspace"
  | "project"
  | "projectConnections"
  | "connection"
  | "connections"
  | "providers"
  | "report"
>;

/**
 * The SQL tabs of every project: opening, restoring, closing and saving them, and what the person
 * types in them. Running is the runner's work.
 */
export class QueryTabs {
  readonly #host: QueryTabsHost;
  readonly #runner: QueryRunner;

  constructor(host: QueryTabsHost, runner: QueryRunner) {
    this.#host = host;
    this.#runner = runner;
  }

  /** Saved queries of the project in front. */
  get saved(): SavedQuery[] {
    return this.#host.workspace.saved;
  }

  all(): QueryTab[] {
    return [...this.#host.allWorkspaces()].flatMap((workspace) => workspace.tabs.queryTabs());
  }

  /* ---------- loading ---------- */

  async load(workspace: Workspace, stillWanted: StillWanted): Promise<void> {
    const { projectId } = workspace;
    if (!projectId) return;
    const { client } = this.#host;
    const [artifacts, saved] = await Promise.allSettled([
      client.request({ kind: "listArtifacts", projectId }),
      client.request({ kind: "listSavedQueries", projectId }),
    ]);
    if (!stillWanted()) return;
    if (saved.status === "fulfilled") workspace.saved = saved.value.savedQueries;
    if (artifacts.status === "fulfilled") this.#restore(workspace, artifacts.value.artifacts);
    const failed = artifacts.status === "rejected" ? artifacts : saved;
    if (failed.status === "rejected") throw failed.reason;
  }

  /** Opens the tabs used last, except those the person closed, and updates the open ones. */
  #restore(workspace: Workspace, artifacts: readonly Artifact[]): void {
    const newestFirst = [...artifacts].sort(
      (a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt),
    );
    const latest = new Set(newestFirst.slice(0, defaults.editor.restoredTabsMax).map((a) => a.id));
    for (const artifact of newestFirst.reverse()) {
      const open = workspace.tabs.find(artifact.id) !== undefined;
      if (open || (latest.has(artifact.id) && !workspace.closedTabs.has(artifact.id)))
        this.openArtifact(workspace, artifact, false);
    }
    const { tabs } = workspace;
    // With an agent the window starts on the conversation, and the tabs wait behind it.
    if (!tabs.active && !canBeAsked(this.#host.providers.selected)) tabs.show();
    if (tabs.activeQuery) this.#runner.ensureResult(tabs.activeQuery);
  }

  /**
   * A result from the agent never comes to the front. Its message shows it, and its tab is marked
   * until it is looked at. Where no agent can be asked there is no conversation to show it, so the
   * result of a paired program opens when nothing else is open.
   */
  artifactChanged(artifact: Artifact): void {
    const home = this.#host.homeOf(artifact.id);
    if (home) {
      const before = home.tabs.find(artifact.id);
      const known = before?.kind === "query" ? before.versions.length : 0;
      const tab = this.openArtifact(home, artifact, false);
      if (artifact.versions.length > known) this.#markUnseen(home, tab);
      return;
    }
    const workspace = this.#host.workspaceOf(artifact.target.connectionId);
    if (!workspace || workspace.closedTabs.has(artifact.id)) return;
    const opens = workspace.tabs.active === null && !canBeAsked(this.#host.providers.selected);
    const tab = this.openArtifact(workspace, artifact, opens);
    this.#markUnseen(workspace, tab);
  }

  #markUnseen(workspace: Workspace, tab: QueryTab): void {
    if (workspace.tabs.activeId === tab.id) return;
    tab.unseen = true;
    if (workspace === this.#host.workspace) announcer.say(`New result in the tab ${tab.title}.`);
  }

  /* ---------- opening ---------- */

  openArtifact(workspace: Workspace, artifact: Artifact, activate: boolean): QueryTab {
    const { tabs, closedTabs } = workspace;
    const existing = tabs.find(artifact.id);
    if (existing?.kind === "query") {
      existing.update(artifact);
      this.#runner.ensureResult(existing);
      if (activate) tabs.activeId = existing.id;
      return existing;
    }
    closedTabs.delete(artifact.id);
    workspace.reopenable = workspace.reopenable.filter((id) => id !== artifact.id);
    const tab = tabs.open(new QueryTab(artifact, this.#editorFor(artifact)), activate);
    if (tab.sql.trim() !== "") tab.editor.refresh();
    this.#runner.ensureResult(tab);
    return tab;
  }

  #editorFor(artifact: Artifact): EditorDocument {
    const { id: artifactId, target } = artifact;
    const { client } = this.#host;
    return new EditorDocument(artifact.draftSql, artifact.draftParams, {
      analyze: async (sql) => {
        const dialect = this.#host.connection(target.connectionId)?.dialect;
        // A tab whose connection was removed cannot run, so its text needs no statements.
        if (!dialect) return [];
        const response = await client.request({ kind: "analyzeSql", dialect, sql });
        return response.statements;
      },
      store: async (sql, params, title) => {
        const response = await client.request({
          kind: "updateDraft",
          artifactId,
          title,
          sql,
          params,
        });
        const tab = this.#host.findTab(artifactId);
        if (tab?.kind === "query") tab.update(response.artifact);
      },
      describe: toServiceError,
      delays: { saveMs: defaults.editor.saveDelayMs, analysisMs: defaults.editor.analysisDelayMs },
    });
  }

  /** A new tab starts on the project default. Existing tabs are never touched. */
  async newQueryTab(
    options: {
      connectionId?: ConnectionId;
      sql?: string;
      title?: string;
      threadId?: ThreadId | null;
      /** False leaves the focus where it is, for a tab opened from a list the person is still in. */
      focus?: boolean;
    } = {},
  ): Promise<QueryTab | null> {
    const connection = options.connectionId
      ? this.#host.connection(options.connectionId)
      : connectionForNewTab(
          this.#host.project?.defaultConnectionId ?? null,
          this.#host.projectConnections,
        );
    if (!connection) return null;
    const workspace = this.#host.workspaceFor(connection.projectId);
    try {
      const response = await this.#host.client.request({
        kind: "createArtifact",
        connectionId: connection.id,
        threadId: options.threadId ?? null,
        title: options.title ?? "Untitled query",
        sql: options.sql ?? "",
        params: [],
      });
      const tab = this.openArtifact(workspace, response.artifact, true);
      if (options.focus !== false) tab.sqlView.focus.request();
      void this.#host.connections.loadCatalog(connection.id);
      return tab;
    } catch (error) {
      this.#host.report(error);
      return null;
    }
  }

  async openSaved(saved: SavedQuery): Promise<void> {
    await this.newQueryTab({
      connectionId: saved.target.connectionId,
      sql: saved.sql,
      title: saved.title,
    });
  }

  /** Opens the Structure tab, on one entry when its id is given. */
  openSchema(connectionId: ConnectionId, selected: string | null = null): void {
    const tab = this.#host.workspace.tabs.open(new SchemaTab(connectionId));
    if (selected) tab.selected = selected;
    void this.#host.connections.loadCatalog(connectionId);
  }

  /**
   * Opens the map of a connection on these tables. Without `shown` it holds them and the ones next
   * to them, and without any table all of the database.
   */
  openMap(
    connectionId: ConnectionId,
    asked: readonly TableRef[],
    shown: readonly TableRef[] | null = null,
  ): void {
    const tab = this.#host.workspace.tabs.open(new MapTab(connectionId));
    tab.start(asked.map(tableKey), shown?.map(tableKey) ?? null);
    void this.#host.connections.loadCatalog(connectionId);
  }

  /** Opens the map on one area of the database. Back leads to all of them. */
  openArea(connectionId: ConnectionId, area: Pick<Area, "key" | "label" | "tables">): void {
    const tab = this.#host.workspace.tabs.open(new MapTab(connectionId));
    const { key, label, tables } = area;
    tab.start([], null);
    tab.openArea({ key, label, nameable: true }, tables.map(tableKey));
    void this.#host.connections.loadCatalog(connectionId);
  }

  /** Shows names for areas on the map, where a person decides about them. */
  showAreaNames(connectionId: ConnectionId, names: readonly AreaName[]): void {
    const tab = this.#host.workspace.tabs.open(new MapTab(connectionId));
    tab.start([], null);
    tab.clearNames();
    tab.offered = names;
    void this.#host.connections.loadCatalog(connectionId);
  }

  /** Creates an unexecuted copy on another connection and opens it. Nothing runs. */
  async copyTabTo(tab: QueryTab, connectionId: ConnectionId): Promise<QueryTab | null> {
    const workspace = this.#host.workspaceOf(connectionId) ?? this.#host.workspace;
    try {
      await tab.editor.save();
      const response = await this.#host.client.request({
        kind: "copyArtifact",
        artifactId: tab.artifactId,
        connectionId,
      });
      const copy = this.openArtifact(workspace, response.artifact, true);
      copy.sqlView.focus.request();
      void this.#host.connections.loadCatalog(connectionId);
      const name = this.#host.connection(connectionId)?.name ?? "the other connection";
      announcer.say(`Copied to ${name}. The copy has not been run.`);
      return copy;
    } catch (error) {
      // The person is looking at this tab, so the failure shows where a run's error shows.
      tab.runError = toServiceError(error);
      return null;
    }
  }

  /**
   * Takes a statement of the agent into the editor of a tab and runs it there. The tab that the
   * agent made for it goes away, unless it was looked at. It can be opened again from its thread.
   */
  async useHere(
    tab: QueryTab,
    { sql, params }: Pick<ArtifactVersion, "sql" | "params">,
    from: ArtifactId,
  ): Promise<void> {
    if (tab.busy) return;
    tab.replaceStatement(tab.asks.statement, sql, params);
    const made = this.all().find((one) => one.artifactId === from && one.unseen);
    if (made) void this.closeTab(made.id, "app");
    await this.#runner.run(tab, { sql, params });
  }

  /** Focuses the exact version an agent message points to. */
  async focusArtifact(artifactId: ArtifactId, version: number | null): Promise<void> {
    const { workspace } = this.#host;
    let tab = workspace.tabs.find(artifactId);
    if (!tab) {
      try {
        const response = await this.#host.client.request({ kind: "openArtifact", artifactId });
        tab = this.openArtifact(workspace, response.artifact, true);
      } catch (error) {
        this.#host.report(error);
        return;
      }
    }
    workspace.tabs.activeId = artifactId;
    if (tab.kind === "query") {
      const target = version ?? tab.versions.at(-1)?.version ?? null;
      if (target !== null) this.#runner.selectVersion(tab, target);
      // The message points at a result. It opens the way that result is best read.
      tab.view = tab.active?.chart ? "chart" : "table";
      tab.foldUntouched();
    }
  }

  /* ---------- closing ---------- */

  /**
   * Closes a tab once it agrees. A query tab also lets go of its artifact and stops its run. A tab
   * that Mirno puts away by itself, and an empty one, are not offered to be opened again.
   */
  async closeTab(id: string, by: "person" | "app" = "person"): Promise<void> {
    const workspace = this.#host.homeOf(id);
    const tab = workspace?.tabs.find(id);
    if (!workspace || !tab) return;
    const outcome = await tab.requestClose();
    if (outcome === "ignored") return;
    if (outcome === "kept") {
      // The reason is shown with the tab, so the tab has to be the one in front.
      workspace.tabs.activeId = id;
      return;
    }
    workspace.tabs.close(id);
    if (tab.kind !== "query") return;
    workspace.closedTabs.add(tab.artifactId);
    if (by === "person" && tab.sql.trim() !== "")
      workspace.reopenable = [...workspace.reopenable, tab.artifactId];
    this.#release(tab);
    const running = tab.advanceRun({ kind: "close" });
    if (running) void this.#runner.cancelQuery(running);
    try {
      await this.#host.client.request({ kind: "closeArtifact", artifactId: tab.artifactId });
    } catch (error) {
      this.#host.report(error);
    }
  }

  /** Opens the tab again that was closed last, with its text and its versions. */
  async reopenTab(): Promise<void> {
    const { workspace } = this.#host;
    const artifactId = workspace.reopenable.at(-1);
    if (artifactId === undefined) return;
    workspace.reopenable = workspace.reopenable.slice(0, -1);
    try {
      const { artifact } = await this.#host.client.request({ kind: "openArtifact", artifactId });
      const tab = this.openArtifact(workspace, artifact, true);
      tab.foldUntouched();
      announcer.say(`Opened ${tab.title} again.`);
    } catch (error) {
      this.#host.report(error);
    }
  }

  /**
   * Keeps what would be lost in every project before the window closes. When that fails the window
   * stays and shows the tab. Closing it again drops it, so the window can always be closed.
   */
  async beforeClose(): Promise<boolean> {
    const tabs = this.all();
    const mayClose = await Promise.all(
      tabs.map(async (tab) => {
        const askedBefore = tab.closing.hasRefused();
        return (await tab.closing.keepAll("Close the window again to drop this.")) || askedBefore;
      }),
    );
    let shown = false;
    tabs.forEach((tab, index) => {
      if (mayClose[index]) return;
      const home = this.#host.homeOf(tab.id);
      if (shown || !home) return;
      shown = true;
      home.tabs.activeId = tab.id;
      this.#host.showWorkspace(home);
    });
    return !shown;
  }

  /** Stops everything that works for a tab that leaves the screen. */
  #release(tab: QueryTab): void {
    tab.editor.dispose();
    this.#runner.stopLoading(tab);
  }

  dispose(): void {
    for (const tab of this.all()) this.#release(tab);
  }

  /* ---------- saved queries ---------- */

  /** Keeps the text of a tab in Saved. Returns whether it is there now. */
  async saveQuery(tab: QueryTab, title: string): Promise<boolean> {
    const { workspace } = this.#host;
    const { sql } = tab;
    try {
      await tab.editor.save();
      const response = await this.#host.client.request({
        kind: "saveQuery",
        artifactId: tab.artifactId,
        title,
      });
      workspace.saved = upsertById(workspace.saved, response.savedQuery);
      tab.savedSql = sql;
      announcer.say(`Saved as ${response.savedQuery.title}.`);
      return true;
    } catch (error) {
      tab.editor.saveError = toServiceError(error);
      return false;
    }
  }

  async deleteSaved(id: string): Promise<void> {
    const { workspace } = this.#host;
    try {
      await this.#host.client.request({ kind: "deleteSavedQuery", savedQueryId: id });
      workspace.saved = workspace.saved.filter((s) => s.id !== id);
    } catch (error) {
      this.#host.report(error);
    }
  }

  /* ---------- connections that go away ---------- */

  /**
   * The person removed a connection in the setup window. Threads and results stay readable, so
   * tabs that used it stay open with their SQL and say why they cannot run. What each kind of tab
   * does is its own business. Returns the artifacts of the tabs that can no longer run.
   */
  connectionRemoved(workspace: Workspace, gone: Connection): ArtifactId[] {
    const cannotRun: ArtifactId[] = [];
    for (const tab of workspace.tabs.tabs) {
      const fate = tab.connectionRemoved(gone);
      if (fate === "close") workspace.tabs.close(tab.id);
      else if (fate === "keep" && tab.artifactId) cannotRun.push(tab.artifactId);
    }
    return cannotRun;
  }
}
