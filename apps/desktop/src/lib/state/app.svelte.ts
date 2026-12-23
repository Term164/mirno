import {
  MirnoClient,
  MirnoError,
  defaults,
  type AccessRequestId,
  type Artifact,
  type ArtifactId,
  type Catalog,
  type Connection,
  type ConnectionId,
  type ContentStorage,
  type Environment,
  type Grant,
  type Project,
  type ProjectId,
  type Proposal,
  type Provider,
  type QueryParam,
  type Receipt,
  type SavedQuery,
  type ServiceError,
  type ServiceEvent,
  type ThreadId,
  type ThreadSummary,
} from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import { announcer } from "../announce.svelte";
import { openSetupPage, type SetupAddressTarget } from "../setup/open";
import { prefs } from "../prefs.svelte";
import { chooseStatement, parametersAt, type Caret, type LocatedStatement } from "../statements";
import { AccessCards, Conversation } from "./conversation.svelte";
import { EditorDocument } from "./editor.svelte";
import { QueryRuns, ResultSet, loadStoredResult, type RunBinding } from "./results.svelte";
import {
  ProposalTab,
  QueryTab,
  SchemaTab,
  connectionForNewTab,
  type ExplainState,
  type Tab,
  type TabSet,
} from "./tabs.svelte";
import { Workspace, upsertById } from "./workspace.svelte";

export type Phase = "starting" | "ready" | "failed";
export type Link = "connected" | "connecting" | "disconnected";

export interface CatalogState {
  status: "loading" | "ready" | "error";
  catalog: Catalog | null;
  error: ServiceError | null;
}

export function toServiceError(error: unknown): ServiceError {
  if (error instanceof MirnoError) return error.detail;
  return { code: "INTERNAL", message: "Something went wrong in the app. Try again." };
}

const caretOf = (tab: QueryTab): Caret => ({
  cursor: tab.cursor,
  from: tab.selectionFrom,
  to: tab.selectionTo,
});

/** Exactly `count` values, with empty ones added at the end where the tab has fewer. */
function bindingsFor(values: readonly QueryParam[], count: number): QueryParam[] {
  const list = values.slice(0, count);
  while (list.length < count)
    list.push({ label: `Parameter ${list.length + 1}`, type: "text", value: null });
  return list;
}

/** From the safest target to the most serious. */
const ENVIRONMENT_ORDER: readonly Environment[] = [
  "local",
  "sandbox",
  "productionDump",
  "production",
  "unclassified",
];

function environmentRank(environment: Environment): number {
  const index = ENVIRONMENT_ORDER.indexOf(environment);
  return index < 0 ? ENVIRONMENT_ORDER.length : index;
}

/** Everything the window shows. All service traffic goes through `client`. */
export class AppState {
  readonly client: MirnoClient;
  phase = $state<Phase>("starting");
  failure = $state.raw<ServiceError | null>(null);
  link = $state<Link>("connected");
  appVersion = $state("");
  /** What happens to conversations and SQL when Mirno closes. */
  contentStorage = $state.raw<ContentStorage>({ kind: "kept" });
  projects = $state.raw<Project[]>([]);
  connections = $state.raw<Connection[]>([]);
  providers = $state.raw<Provider[]>([]);
  /** The project in front, with its tabs and lists. */
  workspace = $state.raw(new Workspace(null));
  /** Every project shown so far. */
  readonly #workspaces = new Map<ProjectId, Workspace>();
  readonly conversations = new SvelteMap<ThreadId, Conversation>();
  readonly access = new AccessCards();
  readonly catalogs = new SvelteMap<ConnectionId, CatalogState>();
  /** Problem from a rail action such as renaming a thread, shown inline. */
  railError = $state.raw<ServiceError | null>(null);
  composerText = $state("");
  sending = $state(false);
  composerError = $state.raw<ServiceError | null>(null);
  providersRefreshing = $state(false);
  /** Wall clock for countdowns and relative times. Tests may replace it. */
  now = $state(Date.now());

  readonly runs: QueryRuns;
  /** Shows the setup window once the service agreed. Replaced in tests. */
  setupOpener: (target: SetupAddressTarget) => boolean = openSetupPage;
  #unsubscribe: (() => void) | null = null;
  #loadSignals = new WeakMap<ResultSet, { cancelled: boolean }>();
  #ticker: ReturnType<typeof setInterval> | null = null;

  constructor(client: MirnoClient) {
    this.client = client;
    this.runs = new QueryRuns(
      client,
      (run, queryId, binding, kind) => this.#onRun(run, queryId, binding, kind),
      (binding) => binding.artifactId !== null && this.#homeOf(binding.artifactId) !== null,
    );
  }

  /* ---------- the project in front ---------- */

  get projectId(): ProjectId | null {
    return this.workspace.projectId;
  }

  get tabs(): TabSet {
    return this.workspace.tabs;
  }

  get threads(): ThreadSummary[] {
    return this.workspace.threads;
  }

  get threadSearch(): string {
    return this.workspace.threadSearch;
  }

  set threadSearch(text: string) {
    this.workspace.threadSearch = text;
  }

  get activeThreadId(): ThreadId | null {
    return this.workspace.activeThreadId;
  }

  set activeThreadId(id: ThreadId | null) {
    this.workspace.activeThreadId = id;
  }

  get saved(): SavedQuery[] {
    return this.workspace.saved;
  }

  get grants(): Grant[] {
    return this.workspace.grants;
  }

  get proposals(): Proposal[] {
    return this.workspace.proposals;
  }

  get receipts(): Receipt[] {
    return this.workspace.receipts;
  }

  get composerAttachments(): ArtifactId[] {
    return this.workspace.attachments;
  }

  get loadError(): ServiceError | null {
    return this.workspace.loadError;
  }

  /* ---------- projects shown so far ---------- */

  #workspaceFor(projectId: ProjectId): Workspace {
    let workspace = this.#workspaces.get(projectId);
    if (!workspace) {
      workspace = new Workspace(projectId);
      this.#workspaces.set(projectId, workspace);
    }
    return workspace;
  }

  /** The project a connection belongs to, when it has been shown. */
  #workspaceOf(connectionId: ConnectionId): Workspace | null {
    const projectId = this.connection(connectionId)?.projectId;
    return (projectId && this.#workspaces.get(projectId)) || null;
  }

  /** The project that has this tab open. */
  #homeOf(tabId: string): Workspace | null {
    for (const workspace of this.#workspaces.values())
      if (workspace.tabs.find(tabId)) return workspace;
    return null;
  }

  #findTab(tabId: string): Tab | undefined {
    return this.#homeOf(tabId)?.tabs.find(tabId);
  }

  #queryTabs(): QueryTab[] {
    return [...this.#workspaces.values()].flatMap((workspace) => workspace.tabs.queryTabs());
  }

  /* ---------- derived ---------- */

  get project(): Project | null {
    return this.projects.find((p) => p.id === this.projectId) ?? null;
  }

  /** The project's connections from the safest target to the most serious, then in the service's order. */
  get projectConnections(): Connection[] {
    return this.projectId ? this.#connectionsOf(this.projectId) : [];
  }

  #connectionsOf(projectId: ProjectId): Connection[] {
    return this.connections
      .filter((c) => c.projectId === projectId)
      .map((connection, order) => ({ connection, order }))
      .sort(
        (a, b) =>
          environmentRank(a.connection.environment) - environmentRank(b.connection.environment) ||
          a.order - b.order,
      )
      .map((entry) => entry.connection);
  }

  #defaultOf(projectId: ProjectId): ConnectionId | null {
    return this.projects.find((p) => p.id === projectId)?.defaultConnectionId ?? null;
  }

  get defaultConnection(): Connection | null {
    const id = this.project?.defaultConnectionId ?? null;
    return this.projectConnections.find((c) => c.id === id) ?? null;
  }

  connection(id: ConnectionId | null | undefined): Connection | null {
    return id ? (this.connections.find((c) => c.id === id) ?? null) : null;
  }

  get activeThread(): ThreadSummary | null {
    return this.threads.find((t) => t.id === this.activeThreadId) ?? null;
  }

  get activeConversation(): Conversation | null {
    return this.activeThreadId ? (this.conversations.get(this.activeThreadId) ?? null) : null;
  }

  provider(id: string | null): Provider | null {
    return id ? (this.providers.find((p) => p.id === id) ?? null) : null;
  }

  /** Provider and model the composer will use. */
  get selectedProvider(): Provider | null {
    const stored = this.provider(prefs.provider);
    if (stored) return stored;
    return this.providers.find((p) => p.status.kind === "ready") ?? this.providers[0] ?? null;
  }

  get selectedModel(): string | null {
    const provider = this.selectedProvider;
    if (!provider) return null;
    return prefs.model && provider.models.includes(prefs.model)
      ? prefs.model
      : (provider.models[0] ?? null);
  }

  /** The connection a prompt would read from: the visible tab's, else the project default. */
  get promptConnection(): Connection | null {
    const tab = this.tabs.active;
    if (tab && tab.kind !== "proposal") {
      const found = this.connection(tab.kind === "query" ? tab.connectionId : tab.connectionId);
      if (found) return found;
    }
    return this.defaultConnection;
  }

  /* ---------- startup ---------- */

  async start(): Promise<void> {
    this.phase = "starting";
    this.failure = null;
    try {
      this.#unsubscribe?.();
      this.#unsubscribe = await this.client.subscribe((event) => this.handle(event));
      const boot = await this.client.request({ kind: "bootstrap" });
      this.appVersion = boot.appVersion;
      this.contentStorage = boot.contentStorage;
      this.projects = boot.projects;
      this.connections = boot.connections;
      this.providers = boot.providers;
      const known = this.projects.some((p) => p.id === this.projectId);
      const projectId = known ? this.projectId : (this.projects[0]?.id ?? null);
      if (projectId) this.workspace = this.#workspaceFor(projectId);
      this.phase = "ready";
      this.#startClock();
      if (projectId) await this.#load(this.workspace, { connect: true });
    } catch (error) {
      this.failure = toServiceError(error);
      this.phase = "failed";
    }
  }

  fail(error: unknown): void {
    this.failure =
      error instanceof Error && !(error instanceof MirnoError)
        ? { code: "APP_NOT_RUNNING", message: error.message }
        : toServiceError(error);
    this.phase = "failed";
  }

  #startClock(): void {
    if (this.#ticker) return;
    this.#ticker = setInterval(() => (this.now = Date.now()), 1000);
  }

  dispose(): void {
    this.#unsubscribe?.();
    this.#unsubscribe = null;
    if (this.#ticker) clearInterval(this.#ticker);
    this.#ticker = null;
    for (const tab of this.#queryTabs()) this.#releaseTab(tab);
  }

  /** The link to the service came back. Everything that may have changed is fetched again. */
  async refetchAfterReconnect(): Promise<void> {
    if (this.phase !== "ready") {
      await this.start();
      return;
    }
    try {
      const boot = await this.client.request({ kind: "bootstrap" });
      this.projects = boot.projects;
      this.connections = boot.connections;
      this.providers = boot.providers;
      // Text that could not be stored while the link was down is stored now.
      const saved = Promise.allSettled(this.#queryTabs().map((tab) => tab.editor.save()));
      if (this.projectId) await this.#load(this.workspace, { connect: true });
      await saved;
    } catch (error) {
      this.workspace.loadError = toServiceError(error);
    }
  }

  /** Brings a project's lists and tabs up to date. What is open stays open. */
  async #load(workspace: Workspace, options: { connect: boolean }): Promise<void> {
    const { projectId } = workspace;
    if (!projectId) return;
    const load = ++workspace.loads;
    workspace.loadError = null;
    const results = await Promise.allSettled([
      this.client.request({ kind: "listArtifacts", projectId }),
      this.client.request({ kind: "listSavedQueries", projectId }),
      this.client.request({ kind: "listGrants", projectId }),
      this.client.request({ kind: "listProposals", projectId }),
      this.client.request({ kind: "listReceipts", projectId }),
      this.#loadThreads(workspace),
    ]);
    if (load !== workspace.loads) return;
    const [artifacts, saved, grants, proposals, receipts] = results;
    if (saved.status === "fulfilled") workspace.saved = saved.value.savedQueries;
    if (grants.status === "fulfilled") workspace.grants = grants.value.grants;
    if (proposals.status === "fulfilled") workspace.proposals = proposals.value.proposals;
    if (receipts.status === "fulfilled") workspace.receipts = receipts.value.receipts;
    const failed = results.find((r): r is PromiseRejectedResult => r.status === "rejected");
    if (failed) workspace.loadError = toServiceError(failed.reason);
    if (artifacts.status === "fulfilled") this.#restoreTabs(workspace, artifacts.value.artifacts);
    const connections = this.#connectionsOf(projectId);
    const target =
      connections.find((c) => c.id === this.#defaultOf(projectId)) ?? connections[0] ?? null;
    if (target) void this.loadCatalog(target.id);
    if (!options.connect) return;
    for (const connection of connections) {
      if (connection.status.kind === "disconnected" && connection.environment === "local")
        void this.connect(connection.id);
    }
  }

  async #loadThreads(workspace: Workspace): Promise<void> {
    const { projectId } = workspace;
    if (!projectId) return;
    const load = ++workspace.threadLoads;
    const response = await this.client.request({
      kind: "listThreads",
      projectId,
      search: workspace.threadSearch.trim() || null,
    });
    if (load === workspace.threadLoads) workspace.threads = response.threads;
  }

  /** Opens the tabs used last, except those the person closed, and updates the open ones. */
  #restoreTabs(workspace: Workspace, artifacts: readonly Artifact[]): void {
    const newestFirst = [...artifacts].sort(
      (a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt),
    );
    const latest = new Set(newestFirst.slice(0, defaults.editor.restoredTabsMax).map((a) => a.id));
    for (const artifact of newestFirst.reverse()) {
      const open = workspace.tabs.find(artifact.id) !== undefined;
      if (open || (latest.has(artifact.id) && !workspace.closedTabs.has(artifact.id)))
        this.#openArtifact(workspace, artifact, false);
    }
    const { tabs } = workspace;
    if (!tabs.active) tabs.activeId = tabs.queryTabs().at(-1)?.id ?? null;
    if (tabs.activeQuery) this.ensureResult(tabs.activeQuery);
  }

  /* ---------- events ---------- */

  handle(event: ServiceEvent): void {
    switch (event.kind) {
      case "query":
        this.runs.handle(event.event);
        break;
      case "agent":
        this.#agent(event.event);
        break;
      case "connection":
        this.#connectionChanged(event.connection);
        break;
      case "project":
        this.projects = upsertById(this.projects, event.project);
        break;
      case "connectionRemoved":
        this.#connectionRemoved(event.connection_id);
        break;
      case "artifact":
        this.#artifactChanged(event.artifact);
        break;
      case "thread":
        this.#threadChanged(event.thread);
        break;
      case "grant":
        this.#grantChanged(event.grant);
        break;
      case "proposal":
        {
          const workspace = this.#workspaceOf(event.proposal.target.connectionId);
          if (workspace) workspace.proposals = upsertById(workspace.proposals, event.proposal);
        }
        break;
      case "receipt":
        {
          const workspace = this.#workspaceOf(event.receipt.target.connectionId);
          if (workspace) workspace.receipts = upsertById(workspace.receipts, event.receipt);
        }
        break;
    }
  }

  /**
   * A result from the agent opens by itself only when nothing else is open. It never takes focus
   * from a tab the person is using.
   */
  #artifactChanged(artifact: Artifact): void {
    const home = this.#homeOf(artifact.id);
    if (home) {
      this.#openArtifact(home, artifact, false);
      return;
    }
    const workspace = this.#workspaceOf(artifact.target.connectionId);
    if (workspace && !workspace.closedTabs.has(artifact.id))
      this.#openArtifact(workspace, artifact, workspace.tabs.active === null);
  }

  #threadChanged(thread: ThreadSummary): void {
    const workspace = this.#workspaces.get(thread.projectId);
    if (!workspace) return;
    const listed = workspace.threads.some((t) => t.id === thread.id);
    // Only the service knows whether a thread matches the search.
    if (!listed && workspace.threadSearch.trim() !== "") {
      this.#loadThreads(workspace).catch(() => undefined);
      return;
    }
    workspace.threads = upsertById(workspace.threads, thread);
  }

  #grantChanged(grant: Grant): void {
    const workspace = this.#workspaces.get(grant.projectId);
    if (workspace) workspace.grants = upsertById(workspace.grants, grant);
  }

  /** A connection was added, edited or reconnected. A new local one connects like the others do. */
  #connectionChanged(connection: Connection): void {
    const before = this.connection(connection.id);
    this.connections = upsertById(this.connections, connection);
    const isNew = before === null || before.revision !== connection.revision;
    if (
      isNew &&
      connection.projectId === this.projectId &&
      connection.environment === "local" &&
      connection.status.kind === "disconnected"
    ) {
      void this.connect(connection.id);
    }
    // A new revision may have other tables behind it, so the cached definitions go.
    if (before && before.revision !== connection.revision) this.catalogs.delete(connection.id);
  }

  /**
   * The person removed a connection in the setup window. Threads and results stay readable, so
   * tabs that used it stay open with their SQL and say why they cannot run. Nothing on it can run.
   */
  #connectionRemoved(id: ConnectionId): void {
    const gone = this.connection(id);
    this.connections = this.connections.filter((c) => c.id !== id);
    this.catalogs.delete(id);
    if (!gone) return;
    for (const workspace of this.#workspaces.values()) {
      const attached: ArtifactId[] = [];
      for (const tab of workspace.tabs.tabs) {
        if (tab.kind === "schema" && tab.connectionId === id) {
          workspace.tabs.close(tab.id);
        } else if (tab.kind === "query" && tab.connectionId === id) {
          tab.removed = { name: gone.name, dialect: gone.dialect };
          attached.push(tab.artifactId);
        }
      }
      workspace.attachments = workspace.attachments.filter((a) => !attached.includes(a));
    }
    for (const card of this.access.cards) {
      if (card.request.target.connectionId === id && card.decision === "pending") {
        this.access.fail(card.request.id, {
          code: "NOT_FOUND",
          message: `${gone.name} was removed, so there is nothing to allow.`,
        });
      }
    }
    announcer.say(
      `${gone.name} was removed. Tabs that used it stay open to read, and nothing can run on it.`,
    );
  }

  /** Asks the service to open the setup window. On the desktop the host opens it. */
  async openSetup(
    target: { projectId?: ProjectId | null; connectionId?: ConnectionId | null } = {},
  ): Promise<void> {
    const address: SetupAddressTarget = {
      projectId: target.projectId ?? null,
      connectionId: target.connectionId ?? null,
    };
    try {
      await this.client.request({ kind: "openSetup", ...address });
    } catch (error) {
      this.railError = toServiceError(error);
      return;
    }
    if (!this.setupOpener(address)) {
      this.railError = {
        code: "CAPABILITY_DISABLED",
        message: "Your browser blocked the setup tab. Allow pop-ups for this page and try again.",
      };
    }
  }

  /** Where "Add a connection" starts: the project in front, unless it is a sample that takes none. */
  get addTarget(): ProjectId | null {
    const project = this.project;
    return project && !project.sampleData ? project.id : null;
  }

  #agent(event: import("@mirno/contracts").AgentEvent): void {
    if (event.kind === "accessRequested") {
      this.access.requested(event.request, event.threadId);
      if (event.threadId)
        this.#conversation(event.threadId).apply(event, (id) => this.provider(id)?.name ?? null);
      return;
    }
    if (event.kind === "accessResolved") {
      this.access.resolved(event.requestId, event.decision);
      return;
    }
    this.#conversation(event.threadId).apply(event, (id) => this.provider(id)?.name ?? null);
    if (event.kind === "turnFinished" && event.outcome === "failed" && event.error) {
      announcer.say(event.error.message, "assertive");
    }
  }

  #conversation(threadId: ThreadId): Conversation {
    let conversation = this.conversations.get(threadId);
    if (!conversation) {
      conversation = new Conversation(threadId);
      this.conversations.set(threadId, conversation);
    }
    return conversation;
  }

  #onRun(
    run: ResultSet,
    queryId: string,
    binding: RunBinding,
    kind: "started" | "finished" | "cancelled" | "failed" | "expired",
  ): void {
    const tab = binding.artifactId ? this.#findTab(binding.artifactId) : undefined;
    if (tab?.kind === "query") {
      // Rows this window passed over are fetched again when the tab shows them.
      if (binding.version !== null && !run.skipped) tab.results.set(binding.version, run);
      if (kind === "started" && binding.version !== null && tab.runningQueryId === null) {
        tab.activeVersion = binding.version;
      }
      if (kind !== "started" && tab.runningQueryId === queryId) tab.runningQueryId = null;
    }
    // News about a query nobody can see is not read out.
    if (!tab || !this.tabs.find(tab.id)) return;
    if (kind === "finished" && run.summary) {
      const rows = run.summary.rows;
      announcer.say(
        `Query finished. ${rows} ${rows === 1 ? "row" : "rows"} in ${Math.round(run.summary.elapsedMs)} milliseconds.`,
      );
    } else if (kind === "failed" && run.error) {
      announcer.say(`Query failed. ${run.error.message}`, "assertive");
    } else if (kind === "cancelled") {
      announcer.say(
        run.cancelConfirmed
          ? "Query stopped."
          : "Stop requested. The server has not confirmed it yet.",
      );
    } else if (kind === "expired") {
      announcer.say("These results expired. Run the query again.");
    }
  }

  /* ---------- projects and connections ---------- */

  async selectProject(projectId: ProjectId): Promise<void> {
    if (projectId === this.projectId) return;
    this.workspace = this.#workspaceFor(projectId);
    // A connection the person disconnected stays that way when they come back.
    await this.#load(this.workspace, { connect: this.workspace.loads === 0 });
  }

  async setDefaultConnection(connectionId: ConnectionId): Promise<void> {
    if (!this.projectId) return;
    try {
      const response = await this.client.request({
        kind: "setDefaultConnection",
        projectId: this.projectId,
        connectionId,
      });
      this.projects = this.projects.map((p) =>
        p.id === response.project.id ? response.project : p,
      );
      void this.loadCatalog(connectionId);
      announcer.say(
        `New tabs will use ${this.connection(connectionId)?.name ?? "the selected connection"}. Open tabs keep their own target.`,
      );
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async connect(connectionId: ConnectionId): Promise<void> {
    try {
      const response = await this.client.request({ kind: "connect", connectionId });
      this.connections = upsertById(this.connections, response.connection);
      void this.loadCatalog(connectionId, true);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async disconnect(connectionId: ConnectionId): Promise<void> {
    try {
      const response = await this.client.request({ kind: "disconnect", connectionId });
      this.connections = upsertById(this.connections, response.connection);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async loadCatalog(connectionId: ConnectionId, refresh = false): Promise<void> {
    const existing = this.catalogs.get(connectionId);
    if (existing?.status === "loading") return;
    if (existing?.status === "ready" && !refresh) return;
    this.catalogs.set(connectionId, {
      status: "loading",
      catalog: existing?.catalog ?? null,
      error: null,
    });
    try {
      const response = await this.client.request({ kind: "getCatalog", connectionId, refresh });
      this.catalogs.set(connectionId, { status: "ready", catalog: response.catalog, error: null });
    } catch (error) {
      this.catalogs.set(connectionId, {
        status: "error",
        catalog: existing?.catalog ?? null,
        error: toServiceError(error),
      });
    }
  }

  /* ---------- tabs and artifacts ---------- */

  #openArtifact(workspace: Workspace, artifact: Artifact, activate: boolean): QueryTab {
    const { tabs, closedTabs } = workspace;
    const existing = tabs.find(artifact.id);
    if (existing?.kind === "query") {
      existing.update(artifact);
      this.ensureResult(existing);
      if (activate) tabs.activeId = existing.id;
      return existing;
    }
    closedTabs.delete(artifact.id);
    const tab = tabs.open(new QueryTab(artifact, this.#editorFor(artifact)), activate);
    if (tab.sql.trim() !== "") tab.editor.refresh();
    this.ensureResult(tab);
    return tab;
  }

  #editorFor(artifact: Artifact): EditorDocument {
    const { id: artifactId, target } = artifact;
    return new EditorDocument(artifact.draftSql, artifact.draftParams, {
      analyze: async (sql) => {
        const dialect = this.connection(target.connectionId)?.dialect;
        // A tab whose connection was removed cannot run, so its text needs no statements.
        if (!dialect) return [];
        const response = await this.client.request({ kind: "analyzeSql", dialect, sql });
        return response.statements;
      },
      store: async (sql, params, title) => {
        const response = await this.client.request({
          kind: "updateDraft",
          artifactId,
          title,
          sql,
          params,
        });
        const tab = this.#findTab(artifactId);
        if (tab?.kind === "query") tab.update(response.artifact);
      },
      describe: toServiceError,
      delays: { saveMs: defaults.editor.saveDelayMs, analysisMs: defaults.editor.analysisDelayMs },
    });
  }

  /**
   * Stores what was typed in every project before the window closes. When that fails the window
   * stays and shows the tab. Closing it again drops the change, so it can always be closed.
   */
  async beforeClose(): Promise<boolean> {
    const tabs = this.#queryTabs();
    const saved = await Promise.allSettled(tabs.map((tab) => tab.editor.flush()));
    let shown = false;
    tabs.forEach((tab, index) => {
      const outcome = saved[index];
      if (outcome?.status !== "rejected" || tab.closeRefused) return;
      this.#refuseClose(tab, outcome.reason, "Close the window again to drop the last change.");
      const home = this.#homeOf(tab.id);
      if (shown || !home) return;
      shown = true;
      home.tabs.activeId = tab.id;
      this.workspace = home;
    });
    return !shown;
  }

  /** Keeps a tab whose last change could not be stored, and says how to drop that change. */
  #refuseClose(tab: QueryTab, reason: unknown, how: string): void {
    tab.closeRefused = true;
    tab.editor.saveError = {
      code: "INTERNAL",
      message: `${toServiceError(reason).message} ${how}`,
    };
    announcer.say(tab.editor.saveError.message, "assertive");
  }

  /** Stops everything that works for a tab that leaves the screen. */
  #releaseTab(tab: QueryTab): void {
    tab.editor.dispose();
    for (const run of tab.results.values()) {
      const signal = this.#loadSignals.get(run);
      if (signal) signal.cancelled = true;
    }
  }

  /** A new tab starts on the project default. Existing tabs are never touched. */
  async newQueryTab(
    options: {
      connectionId?: ConnectionId;
      sql?: string;
      title?: string;
      threadId?: ThreadId | null;
    } = {},
  ): Promise<QueryTab | null> {
    const connection = options.connectionId
      ? this.connection(options.connectionId)
      : connectionForNewTab(this.project?.defaultConnectionId ?? null, this.projectConnections);
    if (!connection) return null;
    const workspace = this.#workspaceFor(connection.projectId);
    try {
      const response = await this.client.request({
        kind: "createArtifact",
        connectionId: connection.id,
        threadId: options.threadId ?? null,
        title: options.title ?? "Untitled query",
        sql: options.sql ?? "",
        params: [],
      });
      const tab = this.#openArtifact(workspace, response.artifact, true);
      tab.focusRequest += 1;
      void this.loadCatalog(connection.id);
      return tab;
    } catch (error) {
      this.railError = toServiceError(error);
      return null;
    }
  }

  async openSchema(connectionId: ConnectionId, table: string | null = null): Promise<void> {
    const tab = this.tabs.open(new SchemaTab(connectionId));
    if (table) tab.selectedTable = table;
    void this.loadCatalog(connectionId);
  }

  async openProposal(proposalId: string): Promise<void> {
    const { workspace } = this;
    workspace.tabs.open(new ProposalTab(proposalId));
    if (!workspace.proposals.some((p) => p.id === proposalId)) {
      try {
        const response = await this.client.request({ kind: "getProposal", proposalId });
        workspace.proposals = upsertById(workspace.proposals, response.proposal);
      } catch (error) {
        this.railError = toServiceError(error);
      }
    }
  }

  /** The last edit is saved first. When that fails the tab stays, and closing it again drops the edit. */
  async closeTab(id: string): Promise<void> {
    const workspace = this.#homeOf(id);
    const tab = workspace?.tabs.find(id);
    if (!workspace || !tab) return;
    if (tab.kind !== "query") {
      workspace.tabs.close(id);
      return;
    }
    if (tab.closing) return;
    if (!tab.closeRefused) {
      tab.closing = true;
      try {
        await tab.editor.flush();
      } catch (error) {
        this.#refuseClose(tab, error, "Close the tab again to drop the last change.");
        return;
      } finally {
        tab.closing = false;
      }
    }
    workspace.closedTabs.add(tab.artifactId);
    workspace.tabs.close(id);
    this.#releaseTab(tab);
    if (tab.runningQueryId) void this.#cancelQuery(tab.runningQueryId);
    try {
      await this.client.request({ kind: "closeArtifact", artifactId: tab.artifactId });
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async #cancelQuery(queryId: string): Promise<void> {
    await this.client.request({ kind: "cancelQuery", queryId }).catch(() => undefined);
  }

  /** Creates an unexecuted copy on another connection and opens it. Nothing runs. */
  async copyTabTo(tab: QueryTab, connectionId: ConnectionId): Promise<QueryTab | null> {
    const workspace = this.#workspaceOf(connectionId) ?? this.workspace;
    try {
      await tab.editor.save();
      const response = await this.client.request({
        kind: "copyArtifact",
        artifactId: tab.artifactId,
        connectionId,
      });
      const copy = this.#openArtifact(workspace, response.artifact, true);
      copy.focusRequest += 1;
      void this.loadCatalog(connectionId);
      const name = this.connection(connectionId)?.name ?? "the other connection";
      announcer.say(`Copied to ${name}. The copy has not been run.`);
      return copy;
    } catch (error) {
      tab.runError = toServiceError(error);
      return null;
    }
  }

  async saveQuery(tab: QueryTab, title: string): Promise<void> {
    const { workspace } = this;
    try {
      await tab.editor.save();
      const response = await this.client.request({
        kind: "saveQuery",
        artifactId: tab.artifactId,
        title,
      });
      workspace.saved = upsertById(workspace.saved, response.savedQuery);
    } catch (error) {
      tab.editor.saveError = toServiceError(error);
    }
  }

  async deleteSaved(id: string): Promise<void> {
    const { workspace } = this;
    try {
      await this.client.request({ kind: "deleteSavedQuery", savedQueryId: id });
      workspace.saved = workspace.saved.filter((s) => s.id !== id);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async openSaved(saved: SavedQuery): Promise<void> {
    await this.newQueryTab({
      connectionId: saved.target.connectionId,
      sql: saved.sql,
      title: saved.title,
    });
  }

  /* ---------- editing ---------- */

  setSql(tab: QueryTab, sql: string): void {
    tab.closeRefused = false;
    tab.editor.setText(sql);
  }

  /** Sets one value. The tab keeps the others, also those another statement needs. */
  setParam(tab: QueryTab, index: number, param: QueryParam): void {
    const params = bindingsFor(tab.params, Math.max(tab.params.length, index + 1));
    params[index] = param;
    tab.closeRefused = false;
    tab.editor.setParams(params);
    tab.missingBindings = false;
  }

  async rename(tab: QueryTab, title: string): Promise<void> {
    // A failure is shown next to the editor.
    await tab.editor.save(title).catch(() => undefined);
  }

  /** The values the statement at the caret needs, with empty ones where the tab has none yet. */
  parametersFor(tab: QueryTab): QueryParam[] {
    return bindingsFor(tab.params, parametersAt(tab.statements, caretOf(tab)));
  }

  /**
   * What Run or Explain sends: the text, caret and values as they are at this moment. Null after
   * telling the person what is missing.
   */
  async #prepare(
    tab: QueryTab,
    scope: "statement" | "script",
  ): Promise<{ sql: string; params: QueryParam[] } | null> {
    // Read before anything is awaited, so typing on does not change what was asked for.
    const { sql: text, params: values } = tab;
    const caret = caretOf(tab);
    const numbered = this.connection(tab.connectionId)?.dialect === "postgres";
    const statementsOf = (sql: string): Promise<readonly LocatedStatement[]> =>
      sql.trim() === "" ? Promise.resolve([]) : tab.editor.statementsOf(sql);
    const chosen = await chooseStatement(text, caret, scope, statementsOf);
    if (chosen?.unclearValues && !numbered) {
      tab.runError = {
        code: "INVALID_REQUEST",
        message:
          "The selection has some of the statement's placeholders, so it is not clear which values belong to it. Select the whole statement.",
        nextAction: "editSql",
      };
      return null;
    }
    if (!chosen) {
      tab.runError = {
        code: "INVALID_REQUEST",
        message: "There is nothing to run. Type a statement first.",
        nextAction: "editSql",
      };
      return null;
    }
    const params = bindingsFor(values, chosen.parameters);
    return this.#allBound(tab, params) ? { sql: chosen.sql, params } : null;
  }

  #allBound(tab: QueryTab, params: readonly QueryParam[]): boolean {
    const missing = params.findIndex((p) => p.value === null);
    tab.missingBindings = missing >= 0;
    if (missing < 0) return true;
    announcer.say(`Parameter ${missing + 1} needs a value before this can run.`, "assertive");
    return false;
  }

  /* ---------- running ---------- */

  runBlockReason(tab: QueryTab): string | null {
    const connection = this.connection(tab.connectionId);
    if (!connection && tab.removed) {
      return `${tab.removed.name} was removed. Copy the query to another connection to run it.`;
    }
    if (!connection) return "This tab's connection is no longer in the project.";
    if (connection.status.kind === "disconnected") return `${connection.name} is disconnected.`;
    if (connection.status.kind === "connecting") return `${connection.name} is connecting.`;
    if (connection.status.kind === "failed")
      return `${connection.name} could not connect. ${connection.status.error.message}`;
    if (connection.capabilities.safeReads.kind === "disabled")
      return connection.capabilities.safeReads.reason;
    if (this.link === "disconnected") return "The service is not reachable.";
    return null;
  }

  async run(
    tab: QueryTab,
    scope: "statement" | "script" = "statement",
    override?: { sql: string; params: QueryParam[] },
  ): Promise<void> {
    if (tab.running) return;
    const blocked = this.runBlockReason(tab);
    if (blocked) {
      tab.runError = { code: "DISCONNECTED", message: blocked, nextAction: "reconnect" };
      announcer.say(blocked, "assertive");
      return;
    }
    // Set before the first await, so a second press does not start a second run.
    tab.starting = true;
    tab.stopRequested = false;
    tab.runError = null;
    try {
      const request =
        override === undefined
          ? await this.#prepare(tab, scope)
          : this.#allBound(tab, override.params)
            ? override
            : null;
      if (!request) return;
      // The run carries its own text. A draft that could not be saved is shown next to the editor.
      if (!override) await tab.editor.save().catch(() => undefined);
      if (tab.stopRequested || !this.#isOpen(tab)) return;
      const response = await this.client.request({
        kind: "runArtifact",
        artifactId: tab.artifactId,
        ...request,
      });
      // The events may have come first, even all of them. Then the tab already has the run.
      const run = tab.results.get(response.version) ?? this.runs.obtain(response.queryId);
      if (!run.ended)
        this.runs.bind(response.queryId, {
          artifactId: tab.artifactId,
          version: response.version,
        });
      tab.results.set(response.version, run);
      tab.activeVersion = response.version;
      tab.view = "table";
      tab.explain = { status: "idle" };
      tab.runningQueryId = run.status === "running" ? response.queryId : null;
      // Stop was pressed, or the tab was closed, before the service had named the query.
      if (tab.stopRequested) await this.cancel(tab);
      else if (!this.#isOpen(tab)) await this.#cancelQuery(response.queryId);
    } catch (error) {
      tab.runError = toServiceError(error);
      announcer.say(tab.runError.message, "assertive");
    } finally {
      tab.starting = false;
    }
  }

  #isOpen(tab: QueryTab): boolean {
    return this.#findTab(tab.id) === tab;
  }

  async cancel(tab: QueryTab): Promise<void> {
    const queryId = tab.runningQueryId;
    if (!queryId) {
      if (tab.starting) tab.stopRequested = true;
      return;
    }
    const run = this.runs.obtain(queryId);
    run.cancelRequested = true;
    try {
      await this.client.request({ kind: "cancelQuery", queryId });
    } catch (error) {
      run.cancelRequested = false;
      tab.runError = toServiceError(error);
    }
  }

  /** Runs the exact SQL of a version again on the tab's own target. */
  async runVersionAgain(tab: QueryTab, version: number): Promise<void> {
    const found = tab.versions.find((v) => v.version === version);
    if (!found) return;
    await this.run(tab, "statement", { sql: found.sql, params: found.params });
  }

  selectVersion(tab: QueryTab, version: number): void {
    tab.activeVersion = version;
    tab.runError = null;
    this.ensureResult(tab);
  }

  /** Makes sure the active version's rows are loading, or marks them expired. */
  ensureResult(tab: QueryTab): void {
    const version = tab.active;
    if (!version || tab.results.has(version.version)) return;
    const result = new ResultSet();
    if (!version.result) return;
    if (!version.resultAvailable) {
      result.columns = version.result.columns;
      result.summary = version.result;
      result.status = "expired";
      tab.results.set(version.version, result);
      return;
    }
    const signal = { cancelled: false };
    this.#loadSignals.set(result, signal);
    tab.results.set(version.version, result);
    void loadStoredResult(this.client, version.result, result, signal);
  }

  async explain(tab: QueryTab): Promise<void> {
    if (tab.explain.status === "loading") return;
    const asked: ExplainState = { status: "loading" };
    // A run started meanwhile puts the plan away, and a late answer does not bring it back.
    const answer = (state: ExplainState): void => {
      if (tab.explain === asked) tab.explain = state;
    };
    tab.explain = asked;
    try {
      const request = await this.#prepare(tab, "statement");
      if (!request) {
        answer({ status: "idle" });
        return;
      }
      const response = await this.client.request({
        kind: "explainArtifact",
        artifactId: tab.artifactId,
        ...request,
      });
      answer({ status: "ready", plan: response.plan, sql: request.sql });
    } catch (error) {
      answer({ status: "error", error: toServiceError(error) });
    }
  }

  async setChart(
    tab: QueryTab,
    version: number,
    chart: import("@mirno/contracts").ChartSpec | null,
  ): Promise<void> {
    try {
      const response = await this.client.request({
        kind: "setChart",
        artifactId: tab.artifactId,
        version,
        chart,
      });
      tab.update(response.artifact);
    } catch (error) {
      tab.runError = toServiceError(error);
    }
  }

  /** Focuses the exact version an agent message points to. */
  async focusArtifact(artifactId: ArtifactId, version: number | null): Promise<void> {
    const { workspace } = this;
    let tab = workspace.tabs.find(artifactId);
    if (!tab) {
      try {
        const response = await this.client.request({ kind: "getArtifact", artifactId });
        tab = this.#openArtifact(workspace, response.artifact, true);
      } catch (error) {
        this.railError = toServiceError(error);
        return;
      }
    }
    workspace.tabs.activeId = artifactId;
    if (tab.kind === "query") {
      const target = version ?? tab.versions.at(-1)?.version ?? null;
      if (target !== null) this.selectVersion(tab, target);
      tab.view = "table";
      tab.sqlOpen = version !== null;
    }
  }

  /* ---------- threads and the conversation ---------- */

  async refreshThreads(): Promise<void> {
    try {
      await this.#loadThreads(this.workspace);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async newThread(): Promise<ThreadSummary | null> {
    const { workspace } = this;
    if (!workspace.projectId) return null;
    try {
      const response = await this.client.request({
        kind: "createThread",
        projectId: workspace.projectId,
        title: null,
      });
      this.#threadChanged(response.thread);
      this.#conversation(response.thread.id).loaded = true;
      workspace.activeThreadId = response.thread.id;
      return response.thread;
    } catch (error) {
      this.railError = toServiceError(error);
      return null;
    }
  }

  async openThread(threadId: ThreadId): Promise<void> {
    const { workspace } = this;
    workspace.activeThreadId = threadId;
    const conversation = this.#conversation(threadId);
    if (conversation.loaded) return;
    try {
      const response = await this.client.request({ kind: "getThread", threadId });
      conversation.load(response.thread.messages);
      for (const message of response.thread.messages) {
        for (const part of message.parts) {
          if (part.kind === "access") {
            this.access.requested(part.request, threadId, part.decision);
            if (part.decision !== "pending") this.access.resolved(part.request.id, part.decision);
          }
        }
      }
      for (const artifactId of response.thread.artifactIds) {
        if (workspace.tabs.find(artifactId)) continue;
        try {
          const found = await this.client.request({ kind: "getArtifact", artifactId });
          this.#openArtifact(workspace, found.artifact, false);
        } catch {
          // An artifact that cannot be fetched stays reachable from its message link.
        }
      }
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async renameThread(threadId: ThreadId, title: string): Promise<void> {
    const trimmed = title.trim();
    if (trimmed === "") return;
    try {
      const response = await this.client.request({
        kind: "updateThread",
        threadId,
        title: trimmed,
        pinned: null,
      });
      this.#threadChanged(response.thread);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async pinThread(threadId: ThreadId, pinned: boolean): Promise<void> {
    try {
      const response = await this.client.request({
        kind: "updateThread",
        threadId,
        title: null,
        pinned,
      });
      this.#threadChanged(response.thread);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async deleteThread(threadId: ThreadId): Promise<void> {
    const { workspace } = this;
    try {
      await this.client.request({ kind: "deleteThread", threadId });
      workspace.threads = workspace.threads.filter((t) => t.id !== threadId);
      this.conversations.delete(threadId);
      if (workspace.activeThreadId === threadId) workspace.activeThreadId = null;
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  attach(artifactId: ArtifactId): void {
    const { workspace } = this;
    if (!workspace.attachments.includes(artifactId))
      workspace.attachments = [...workspace.attachments, artifactId];
  }

  detach(artifactId: ArtifactId): void {
    const { workspace } = this;
    workspace.attachments = workspace.attachments.filter((id) => id !== artifactId);
  }

  async send(): Promise<void> {
    const text = this.composerText.trim();
    if (text === "" || this.sending) return;
    const provider = this.selectedProvider;
    const connection = this.promptConnection;
    if (!provider || provider.status.kind !== "ready") {
      this.composerError = {
        code: "PROVIDER_UNAVAILABLE",
        message: "Choose a provider that is ready before sending.",
        nextAction: "openProviderSetup",
      };
      return;
    }
    if (!connection) {
      this.composerError = {
        code: "INVALID_REQUEST",
        message: "This project has no connection to ask about.",
      };
      return;
    }
    const { workspace, composerText: typed } = this;
    const { attachments } = workspace;
    this.sending = true;
    this.composerError = null;
    // The field is free for the next message at once. A message that was not sent comes back.
    this.composerText = "";
    workspace.attachments = [];
    try {
      const threadId = workspace.activeThreadId ?? (await this.newThread())?.id;
      if (!threadId) {
        this.#returnToComposer(workspace, typed, attachments);
        return;
      }
      const response = await this.client.request({
        kind: "sendPrompt",
        threadId,
        connectionId: connection.id,
        providerId: provider.id,
        model: this.selectedModel,
        text,
        attachments,
      });
      this.#conversation(threadId).addUserMessage(response.message);
    } catch (error) {
      this.#returnToComposer(workspace, typed, attachments);
      this.composerError = toServiceError(error);
    } finally {
      this.sending = false;
    }
  }

  #returnToComposer(workspace: Workspace, text: string, attachments: ArtifactId[]): void {
    this.composerText = this.composerText === "" ? text : `${text}\n${this.composerText}`;
    workspace.attachments = [...new Set([...attachments, ...workspace.attachments])];
  }

  async stop(): Promise<void> {
    const conversation = this.activeConversation;
    if (!conversation || !this.activeThreadId) return;
    conversation.stopping = true;
    try {
      await this.client.request({ kind: "stopTurn", threadId: this.activeThreadId });
    } catch (error) {
      conversation.stopping = false;
      this.composerError = toServiceError(error);
    }
  }

  /**
   * Allow only asks. The service then shows a native confirmation, and the response can take as long
   * as the person does, so there is no timeout. The card shows Allowed only when the service says so.
   */
  async resolveAccess(
    requestId: AccessRequestId,
    allow: boolean,
    deniedColumns: string[],
  ): Promise<void> {
    if (allow) this.access.setConfirming(requestId, true);
    try {
      const response = await this.client.request({
        kind: "resolveAccess",
        accessRequestId: requestId,
        allow,
        deniedColumns,
      });
      if (!allow || response.grant === null) this.access.resolved(requestId, "denied");
    } catch (error) {
      this.access.fail(requestId, toServiceError(error));
    }
  }

  async revokeGrant(grantId: string): Promise<void> {
    try {
      const response = await this.client.request({ kind: "revokeGrant", grantId });
      this.#grantChanged(response.grant);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async refreshProviders(): Promise<void> {
    this.providersRefreshing = true;
    try {
      const response = await this.client.request({ kind: "listProviders", refresh: true });
      this.providers = response.providers;
    } catch (error) {
      this.railError = toServiceError(error);
    } finally {
      this.providersRefreshing = false;
    }
  }

  async discardProposal(proposalId: string): Promise<void> {
    const { workspace } = this;
    try {
      const response = await this.client.request({ kind: "discardProposal", proposalId });
      workspace.proposals = upsertById(workspace.proposals, response.proposal);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async openReview(proposalId: string): Promise<void> {
    try {
      await this.client.request({ kind: "openReview", proposalId });
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async copyProposal(proposalId: string, connectionId: ConnectionId): Promise<void> {
    const { workspace } = this;
    try {
      const response = await this.client.request({
        kind: "copyProposal",
        proposalId,
        connectionId,
      });
      workspace.proposals = upsertById(workspace.proposals, response.proposal);
      await this.openProposal(response.proposal.id);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }
}
