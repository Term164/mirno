import {
  MirnoClient,
  MirnoError,
  type AccessRequestId,
  type Artifact,
  type ArtifactId,
  type Catalog,
  type Connection,
  type ConnectionId,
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
import { locateStatements, statementAt } from "../statements";
import { AccessCards, Conversation } from "./conversation.svelte";
import { QueryRuns, ResultSet, loadStoredResult, type RunBinding } from "./results.svelte";
import { ProposalTab, QueryTab, SchemaTab, TabSet, connectionForNewTab } from "./tabs.svelte";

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

const upsert = <T>(list: readonly T[], item: T, same: (a: T, b: T) => boolean): T[] => {
  const at = list.findIndex((existing) => same(existing, item));
  if (at < 0) return [...list, item];
  const next = [...list];
  next[at] = item;
  return next;
};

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
  projects = $state.raw<Project[]>([]);
  connections = $state.raw<Connection[]>([]);
  providers = $state.raw<Provider[]>([]);
  projectId = $state<ProjectId | null>(null);
  threads = $state.raw<ThreadSummary[]>([]);
  threadSearch = $state("");
  activeThreadId = $state<ThreadId | null>(null);
  readonly conversations = new SvelteMap<ThreadId, Conversation>();
  readonly access = new AccessCards();
  saved = $state.raw<SavedQuery[]>([]);
  grants = $state.raw<Grant[]>([]);
  proposals = $state.raw<Proposal[]>([]);
  receipts = $state.raw<Receipt[]>([]);
  readonly catalogs = new SvelteMap<ConnectionId, CatalogState>();
  readonly tabs = new TabSet();
  /** Problem from a rail action such as renaming a thread, shown inline. */
  railError = $state.raw<ServiceError | null>(null);
  loadError = $state.raw<ServiceError | null>(null);
  composerText = $state("");
  composerAttachments = $state.raw<ArtifactId[]>([]);
  sending = $state(false);
  composerError = $state.raw<ServiceError | null>(null);
  providersRefreshing = $state(false);
  /** Wall clock for countdowns and relative times. Tests may replace it. */
  now = $state(Date.now());

  readonly runs: QueryRuns;
  /** Shows the setup window once the service agreed. Replaced in tests. */
  setupOpener: (target: SetupAddressTarget) => boolean = openSetupPage;
  #unsubscribe: (() => void) | null = null;
  #analysisSeq = new WeakMap<QueryTab, number>();
  #draftTimers = new WeakMap<QueryTab, ReturnType<typeof setTimeout>>();
  #loadSignals = new WeakMap<ResultSet, { cancelled: boolean }>();
  #ticker: ReturnType<typeof setInterval> | null = null;
  #searchSeq = 0;

  constructor(client: MirnoClient) {
    this.client = client;
    this.runs = new QueryRuns(client, (run, queryId, binding, kind) =>
      this.#onRun(run, queryId, binding, kind),
    );
  }

  /* ---------- derived ---------- */

  get project(): Project | null {
    return this.projects.find((p) => p.id === this.projectId) ?? null;
  }

  /** The project's connections from the safest target to the most serious, then in the service's order. */
  get projectConnections(): Connection[] {
    return this.connections
      .filter((c) => c.projectId === this.projectId)
      .map((connection, order) => ({ connection, order }))
      .sort(
        (a, b) =>
          environmentRank(a.connection.environment) - environmentRank(b.connection.environment) ||
          a.order - b.order,
      )
      .map((entry) => entry.connection);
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
      this.projects = boot.projects;
      this.connections = boot.connections;
      this.providers = boot.providers;
      const first = this.projects[0]?.id ?? null;
      this.projectId = this.projects.some((p) => p.id === this.projectId) ? this.projectId : first;
      this.phase = "ready";
      this.#startClock();
      if (this.projectId) await this.loadProject(this.projectId);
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
      if (this.projectId) await this.loadProject(this.projectId, { keepTabs: true });
    } catch (error) {
      this.loadError = toServiceError(error);
    }
  }

  async loadProject(projectId: ProjectId, options: { keepTabs?: boolean } = {}): Promise<void> {
    this.projectId = projectId;
    this.loadError = null;
    const results = await Promise.allSettled([
      this.client.request({
        kind: "listThreads",
        projectId,
        search: this.threadSearch.trim() || null,
      }),
      this.client.request({ kind: "listArtifacts", projectId }),
      this.client.request({ kind: "listSavedQueries", projectId }),
      this.client.request({ kind: "listGrants", projectId }),
      this.client.request({ kind: "listProposals", projectId }),
      this.client.request({ kind: "listReceipts", projectId }),
    ]);
    const [threads, artifacts, saved, grants, proposals, receipts] = results;
    if (threads.status === "fulfilled") this.threads = threads.value.threads;
    if (saved.status === "fulfilled") this.saved = saved.value.savedQueries;
    if (grants.status === "fulfilled") this.grants = grants.value.grants;
    if (proposals.status === "fulfilled") this.proposals = proposals.value.proposals;
    if (receipts.status === "fulfilled") this.receipts = receipts.value.receipts;
    const failed = results.find((r): r is PromiseRejectedResult => r.status === "rejected");
    if (failed) this.loadError = toServiceError(failed.reason);
    if (artifacts.status === "fulfilled") {
      if (!options.keepTabs) this.tabs.clear();
      const latest = [...artifacts.value.artifacts]
        .sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt))
        .slice(0, 12)
        .reverse();
      for (const artifact of latest) this.openArtifact(artifact, false);
      const newest = latest.at(-1);
      if (newest && !this.tabs.active) this.tabs.activeId = newest.id;
      const tab = this.tabs.active;
      if (tab?.kind === "query") this.ensureResult(tab);
    }
    const target = this.defaultConnection ?? this.projectConnections[0] ?? null;
    if (target) void this.loadCatalog(target.id);
    for (const connection of this.projectConnections) {
      if (connection.status.kind === "disconnected" && connection.environment === "local")
        void this.connect(connection.id);
    }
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
        this.projects = upsert(this.projects, event.project, (a, b) => a.id === b.id);
        break;
      case "connectionRemoved":
        this.#connectionRemoved(event.connection_id);
        break;
      case "artifact":
        // A result from the agent opens by itself only when nothing else is open. It never takes
        // focus from a tab the person is using.
        this.openArtifact(event.artifact, this.tabs.active === null);
        break;
      case "thread":
        if (event.thread.projectId === this.projectId) {
          this.threads = upsert(this.threads, event.thread, (a, b) => a.id === b.id);
        }
        break;
      case "grant":
        this.grants = upsert(this.grants, event.grant, (a, b) => a.id === b.id);
        break;
      case "proposal":
        this.proposals = upsert(this.proposals, event.proposal, (a, b) => a.id === b.id);
        break;
      case "receipt":
        this.receipts = upsert(this.receipts, event.receipt, (a, b) => a.id === b.id);
        break;
    }
  }

  /** A connection was added, edited or reconnected. A new local one connects like the others do. */
  #connectionChanged(connection: Connection): void {
    const before = this.connection(connection.id);
    this.connections = upsert(this.connections, connection, (a, b) => a.id === b.id);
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
    const attached: ArtifactId[] = [];
    for (const tab of this.tabs.tabs) {
      if (tab.kind === "schema" && tab.connectionId === id) {
        this.tabs.close(tab.id);
      } else if (tab.kind === "query" && tab.connectionId === id) {
        tab.removed = { name: gone.name, dialect: gone.dialect };
        attached.push(tab.artifactId);
      }
    }
    this.composerAttachments = this.composerAttachments.filter((a) => !attached.includes(a));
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
    const tab = binding.artifactId ? this.tabs.find(binding.artifactId) : undefined;
    if (tab?.kind === "query") {
      if (binding.version !== null) tab.results.set(binding.version, run);
      if (kind === "started" && binding.version !== null && tab.runningQueryId === null) {
        tab.activeVersion = binding.version;
      }
      if (kind !== "started" && tab.runningQueryId === queryId) tab.runningQueryId = null;
    }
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
    this.activeThreadId = null;
    this.catalogs.clear();
    await this.loadProject(projectId);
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
      this.connections = upsert(this.connections, response.connection, (a, b) => a.id === b.id);
      void this.loadCatalog(connectionId, true);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async disconnect(connectionId: ConnectionId): Promise<void> {
    try {
      const response = await this.client.request({ kind: "disconnect", connectionId });
      this.connections = upsert(this.connections, response.connection, (a, b) => a.id === b.id);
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

  openArtifact(artifact: Artifact, activate: boolean): QueryTab {
    const existing = this.tabs.find(artifact.id);
    if (existing?.kind === "query") {
      existing.update(artifact);
      if (activate) this.tabs.activeId = existing.id;
      return existing;
    }
    const tab = this.tabs.open(new QueryTab(artifact), activate);
    this.ensureResult(tab);
    return tab;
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
    try {
      const response = await this.client.request({
        kind: "createArtifact",
        connectionId: connection.id,
        threadId: options.threadId ?? null,
        title: options.title ?? "Untitled query",
        sql: options.sql ?? "",
        params: [],
      });
      const tab = this.openArtifact(response.artifact, true);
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
    this.tabs.open(new ProposalTab(proposalId));
    if (!this.proposals.some((p) => p.id === proposalId)) {
      try {
        const response = await this.client.request({ kind: "getProposal", proposalId });
        this.proposals = upsert(this.proposals, response.proposal, (a, b) => a.id === b.id);
      } catch (error) {
        this.railError = toServiceError(error);
      }
    }
  }

  async closeTab(id: string): Promise<void> {
    const tab = this.tabs.find(id);
    if (!tab) return;
    this.tabs.close(id);
    if (tab.kind === "query") {
      const timer = this.#draftTimers.get(tab);
      if (timer) clearTimeout(timer);
      for (const run of tab.results.values()) {
        const signal = this.#loadSignals.get(run);
        if (signal) signal.cancelled = true;
      }
      if (tab.runningQueryId)
        void this.client
          .request({ kind: "cancelQuery", queryId: tab.runningQueryId })
          .catch(() => undefined);
      try {
        await this.client.request({ kind: "closeArtifact", artifactId: tab.artifactId });
      } catch (error) {
        this.railError = toServiceError(error);
      }
    }
  }

  /** Creates an unexecuted copy on another connection and opens it. Nothing runs. */
  async copyTabTo(tab: QueryTab, connectionId: ConnectionId): Promise<QueryTab | null> {
    try {
      await this.flushDraft(tab);
      const response = await this.client.request({
        kind: "copyArtifact",
        artifactId: tab.artifactId,
        connectionId,
      });
      const copy = this.openArtifact(response.artifact, true);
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
    try {
      await this.flushDraft(tab);
      const response = await this.client.request({
        kind: "saveQuery",
        artifactId: tab.artifactId,
        title,
      });
      this.saved = upsert(this.saved, response.savedQuery, (a, b) => a.id === b.id);
    } catch (error) {
      tab.saveError = toServiceError(error);
    }
  }

  async deleteSaved(id: string): Promise<void> {
    try {
      await this.client.request({ kind: "deleteSavedQuery", savedQueryId: id });
      this.saved = this.saved.filter((s) => s.id !== id);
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
    tab.sql = sql;
    this.#scheduleDraft(tab);
    this.#scheduleAnalysis(tab);
  }

  setParams(tab: QueryTab, params: QueryParam[]): void {
    tab.params = params;
    tab.missingBindings = false;
    this.#scheduleDraft(tab);
  }

  #scheduleDraft(tab: QueryTab): void {
    const previous = this.#draftTimers.get(tab);
    if (previous) clearTimeout(previous);
    this.#draftTimers.set(
      tab,
      setTimeout(() => void this.flushDraft(tab), 500),
    );
  }

  /** Saves the draft now. Called before a run so the artifact matches what is on screen. */
  async flushDraft(tab: QueryTab): Promise<void> {
    const timer = this.#draftTimers.get(tab);
    if (timer) clearTimeout(timer);
    this.#draftTimers.delete(tab);
    try {
      const response = await this.client.request({
        kind: "updateDraft",
        artifactId: tab.artifactId,
        title: null,
        sql: tab.sql,
        params: tab.params,
      });
      tab.update(response.artifact);
      tab.saveError = null;
    } catch (error) {
      tab.saveError = toServiceError(error);
      throw error;
    }
  }

  async rename(tab: QueryTab, title: string): Promise<void> {
    try {
      const response = await this.client.request({
        kind: "updateDraft",
        artifactId: tab.artifactId,
        title,
        sql: tab.sql,
        params: tab.params,
      });
      tab.update(response.artifact);
    } catch (error) {
      tab.saveError = toServiceError(error);
    }
  }

  #scheduleAnalysis(tab: QueryTab): void {
    const seq = (this.#analysisSeq.get(tab) ?? 0) + 1;
    this.#analysisSeq.set(tab, seq);
    const connection = this.connection(tab.connectionId);
    if (!connection) return;
    const text = tab.sql;
    setTimeout(() => {
      if (this.#analysisSeq.get(tab) !== seq) return;
      this.client.request({ kind: "analyzeSql", dialect: connection.dialect, sql: text }).then(
        (response) => {
          if (this.#analysisSeq.get(tab) !== seq || tab.sql !== text) return;
          tab.statements = locateStatements(text, response.statements);
        },
        () => {
          if (this.#analysisSeq.get(tab) === seq) tab.statements = [];
        },
      );
    }, 150);
  }

  analyzeNow(tab: QueryTab): void {
    this.#scheduleAnalysis(tab);
  }

  /** Statement text and its parameter count for a Run request. */
  statementForRun(
    tab: QueryTab,
    scope: "statement" | "script",
  ): { sql: string; parameters: number } | null {
    if (scope === "script") {
      const total = tab.statements.reduce(
        (sum, s) => sum + (s.classification.kind === "read" ? s.classification.parameters : 0),
        0,
      );
      return tab.sql.trim() === "" ? null : { sql: tab.sql, parameters: total };
    }
    if (tab.selectionFrom !== tab.selectionTo) {
      const sql = tab.sql.slice(tab.selectionFrom, tab.selectionTo);
      if (sql.trim() === "") return null;
      const within = tab.statements.find(
        (s) => s.from <= tab.selectionFrom && s.to >= tab.selectionTo,
      );
      return {
        sql,
        parameters:
          within && within.classification.kind === "read"
            ? within.classification.parameters
            : tab.params.length,
      };
    }
    const located = statementAt(tab.statements, tab.cursor);
    if (located) {
      return {
        sql: located.sql,
        parameters: located.classification.kind === "read" ? located.classification.parameters : 0,
      };
    }
    return tab.sql.trim() === "" ? null : { sql: tab.sql, parameters: tab.params.length };
  }

  /** Parameters the editor currently implies. Extends the list with empty bindings, never drops values. */
  parametersFor(tab: QueryTab): QueryParam[] {
    const statement = this.statementForRun(tab, "statement");
    const count = statement?.parameters ?? 0;
    const list = [...tab.params];
    while (list.length < count)
      list.push({ label: `Parameter ${list.length + 1}`, type: "text", value: null });
    return list.slice(0, count);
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
    let sql: string;
    let params: QueryParam[];
    if (override) {
      sql = override.sql;
      params = override.params;
    } else {
      const statement = this.statementForRun(tab, scope);
      if (!statement) {
        tab.runError = {
          code: "INVALID_REQUEST",
          message: "There is nothing to run. Type a statement first.",
          nextAction: "editSql",
        };
        return;
      }
      sql = statement.sql;
      params = this.parametersFor(tab).slice(0, statement.parameters);
    }
    const missing = params.findIndex((p) => p.value === null);
    if (missing >= 0) {
      tab.missingBindings = true;
      announcer.say(`Parameter ${missing + 1} needs a value before this can run.`, "assertive");
      return;
    }
    tab.runError = null;
    tab.missingBindings = false;
    try {
      if (!override) await this.flushDraft(tab);
      const response = await this.client.request({
        kind: "runArtifact",
        artifactId: tab.artifactId,
        sql,
        params,
      });
      const run = this.runs.obtain(response.queryId);
      this.runs.bind(response.queryId, { artifactId: tab.artifactId, version: response.version });
      tab.results.set(response.version, run);
      tab.activeVersion = response.version;
      tab.view = "table";
      tab.explain = { status: "idle" };
      tab.runningQueryId = run.status === "running" ? response.queryId : null;
    } catch (error) {
      tab.runError = toServiceError(error);
      announcer.say(tab.runError.message, "assertive");
    }
  }

  async cancel(tab: QueryTab): Promise<void> {
    const queryId = tab.runningQueryId;
    if (!queryId) return;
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
    const statement = this.statementForRun(tab, "statement");
    if (!statement) return;
    tab.explain = { status: "loading" };
    try {
      const params = this.parametersFor(tab).slice(0, statement.parameters);
      if (params.some((p) => p.value === null)) {
        tab.missingBindings = true;
        tab.explain = { status: "idle" };
        return;
      }
      const response = await this.client.request({
        kind: "explainArtifact",
        artifactId: tab.artifactId,
        sql: statement.sql,
        params,
      });
      tab.explain = { status: "ready", plan: response.plan, sql: statement.sql };
    } catch (error) {
      tab.explain = { status: "error", error: toServiceError(error) };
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
    let tab = this.tabs.find(artifactId);
    if (!tab) {
      try {
        const response = await this.client.request({ kind: "getArtifact", artifactId });
        tab = this.openArtifact(response.artifact, true);
      } catch (error) {
        this.railError = toServiceError(error);
        return;
      }
    }
    this.tabs.activeId = artifactId;
    if (tab.kind === "query") {
      const target = version ?? tab.versions.at(-1)?.version ?? null;
      if (target !== null) this.selectVersion(tab, target);
      tab.view = "table";
      tab.sqlOpen = version !== null;
    }
  }

  /* ---------- threads and the conversation ---------- */

  async refreshThreads(): Promise<void> {
    if (!this.projectId) return;
    const seq = ++this.#searchSeq;
    try {
      const response = await this.client.request({
        kind: "listThreads",
        projectId: this.projectId,
        search: this.threadSearch.trim() || null,
      });
      if (seq === this.#searchSeq) this.threads = response.threads;
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async newThread(): Promise<ThreadSummary | null> {
    if (!this.projectId) return null;
    try {
      const response = await this.client.request({
        kind: "createThread",
        projectId: this.projectId,
        title: null,
      });
      this.threads = upsert(this.threads, response.thread, (a, b) => a.id === b.id);
      this.#conversation(response.thread.id).loaded = true;
      this.activeThreadId = response.thread.id;
      return response.thread;
    } catch (error) {
      this.railError = toServiceError(error);
      return null;
    }
  }

  async openThread(threadId: ThreadId): Promise<void> {
    this.activeThreadId = threadId;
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
        if (this.tabs.find(artifactId)) continue;
        try {
          const found = await this.client.request({ kind: "getArtifact", artifactId });
          this.openArtifact(found.artifact, false);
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
      this.threads = upsert(this.threads, response.thread, (a, b) => a.id === b.id);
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
      this.threads = upsert(this.threads, response.thread, (a, b) => a.id === b.id);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  async deleteThread(threadId: ThreadId): Promise<void> {
    try {
      await this.client.request({ kind: "deleteThread", threadId });
      this.threads = this.threads.filter((t) => t.id !== threadId);
      this.conversations.delete(threadId);
      if (this.activeThreadId === threadId) this.activeThreadId = null;
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }

  attach(artifactId: ArtifactId): void {
    if (!this.composerAttachments.includes(artifactId))
      this.composerAttachments = [...this.composerAttachments, artifactId];
  }

  detach(artifactId: ArtifactId): void {
    this.composerAttachments = this.composerAttachments.filter((id) => id !== artifactId);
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
    this.sending = true;
    this.composerError = null;
    try {
      let thread = this.activeThread;
      if (!thread) {
        thread = await this.newThread();
        if (!thread) return;
      }
      const conversation = this.#conversation(thread.id);
      const response = await this.client.request({
        kind: "sendPrompt",
        threadId: thread.id,
        connectionId: connection.id,
        providerId: provider.id,
        model: this.selectedModel,
        text,
        attachments: this.composerAttachments,
      });
      conversation.addUserMessage(response.message);
      this.composerText = "";
      this.composerAttachments = [];
    } catch (error) {
      this.composerError = toServiceError(error);
    } finally {
      this.sending = false;
    }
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
      this.grants = upsert(this.grants, response.grant, (a, b) => a.id === b.id);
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
    try {
      const response = await this.client.request({ kind: "discardProposal", proposalId });
      this.proposals = upsert(this.proposals, response.proposal, (a, b) => a.id === b.id);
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
    try {
      const response = await this.client.request({
        kind: "copyProposal",
        proposalId,
        connectionId,
      });
      this.proposals = upsert(this.proposals, response.proposal, (a, b) => a.id === b.id);
      await this.openProposal(response.proposal.id);
    } catch (error) {
      this.railError = toServiceError(error);
    }
  }
}
