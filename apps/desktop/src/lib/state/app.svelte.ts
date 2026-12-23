import {
  MirnoClient,
  MirnoError,
  assertNever,
  toServiceError,
  type Artifact,
  type Connection,
  type ConnectionId,
  type ContentStorage,
  type Project,
  type ProjectId,
  type Provider,
  type ServiceError,
  type ServiceEvent,
} from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import { FocusSignal } from "../focus.svelte";
import { prefs } from "../prefs.svelte";
import { openSetupPage, type SetupAddressTarget } from "../setup/open";
import type { ConnectionState } from "../transport";
import { AccessState } from "./access.svelte";
import { ConnectionsState } from "./connections.svelte";
import type { StateHost } from "./host";
import { AgentProgramsState } from "./agent-programs.svelte";
import { ProgramsState } from "./programs.svelte";
import { ProposalsState } from "./proposals.svelte";
import { QueryRunner } from "./query-runner.svelte";
import { QueryTabs } from "./query-tabs.svelte";
import type { Tab, TabLookup, TabSet } from "./tabs.svelte";
import { ThreadsState } from "./threads.svelte";
import { Workspace, upsertById } from "./workspace.svelte";

export type Phase = "starting" | "ready" | "failed";

/**
 * What the window shows. It starts up, follows the link to the service, sends each event to the
 * part that owns it and keeps the projects. The parts own the rest: connections, threads and the
 * composer, query tabs and runs, access and grants, paired programs, and proposals. All service traffic goes
 * through `client`.
 */
export class AppState implements StateHost {
  readonly client: MirnoClient;
  phase = $state<Phase>("starting");
  failure = $state.raw<ServiceError | null>(null);
  link = $state<ConnectionState>("connected");
  appVersion = $state("");
  /** What happens to conversations and SQL when Mirno closes. */
  contentStorage = $state.raw<ContentStorage>({ kind: "kept" });
  projects = $state.raw<Project[]>([]);
  providers = $state.raw<Provider[]>([]);
  /** The project in front, with its tabs and lists. */
  workspace = $state.raw(new Workspace(null));
  /** Every project shown so far. */
  readonly #workspaces = new Map<ProjectId, Workspace>();
  /** Asks for the work itself to be seen, without a pane over it. */
  readonly workFocus = new FocusSignal();
  /** Problem from an action in the project pane, such as renaming a thread, shown inline. */
  railError = $state.raw<ServiceError | null>(null);
  providersRefreshing = $state(false);
  /** Wall clock for countdowns and relative times. Tests may replace it. */
  now = $state(Date.now());

  readonly connections: ConnectionsState;
  readonly threads: ThreadsState;
  readonly queries: QueryTabs;
  readonly runner: QueryRunner;
  readonly access: AccessState;
  readonly programs: ProgramsState;
  readonly agentPrograms: AgentProgramsState;
  readonly proposals: ProposalsState;
  /** What a tab asks of the window to describe itself. */
  readonly tabLookup: TabLookup = {
    connection: (id) => this.connection(id),
    proposal: (id) => this.proposals.find(id),
  };
  /** Shows the setup window once the service agreed. Replaced in tests. */
  setupOpener: (target: SetupAddressTarget) => boolean = openSetupPage;
  #unsubscribe: (() => void) | null = null;
  #ticker: ReturnType<typeof setInterval> | null = null;
  #linkLost = false;

  constructor(client: MirnoClient) {
    this.client = client;
    this.connections = new ConnectionsState(this);
    this.access = new AccessState(this);
    this.programs = new ProgramsState(this);
    this.agentPrograms = new AgentProgramsState(this, (provider) => {
      this.providers = this.providers.map((p) => (p.id === provider.id ? provider : p));
    });
    this.proposals = new ProposalsState(this);
    this.runner = new QueryRunner(this);
    this.queries = new QueryTabs(this, this.runner);
    this.threads = new ThreadsState(this);
  }

  /* ---------- the project in front ---------- */

  get projectId(): ProjectId | null {
    return this.workspace.projectId;
  }

  get tabs(): TabSet {
    return this.workspace.tabs;
  }

  get loadError(): ServiceError | null {
    return this.workspace.loadError;
  }

  get project(): Project | null {
    return this.projects.find((p) => p.id === this.projectId) ?? null;
  }

  /** The project's connections from the safest target to the most serious. */
  get projectConnections(): Connection[] {
    return this.projectId ? this.connections.ofProject(this.projectId) : [];
  }

  get defaultConnection(): Connection | null {
    const id = this.project?.defaultConnectionId ?? null;
    return this.projectConnections.find((c) => c.id === id) ?? null;
  }

  /** Where "Add a connection" starts: the project in front, unless it is a sample that takes none. */
  get addTarget(): ProjectId | null {
    const project = this.project;
    return project && !project.sampleData ? project.id : null;
  }

  connection(id: ConnectionId | null | undefined): Connection | null {
    return this.connections.get(id);
  }

  get linkUp(): boolean {
    return this.link !== "disconnected";
  }

  report(error: unknown): void {
    this.railError = toServiceError(error);
  }

  /* ---------- projects shown so far ---------- */

  workspaceFor(projectId: ProjectId): Workspace {
    let workspace = this.#workspaces.get(projectId);
    if (!workspace) {
      workspace = new Workspace(projectId);
      this.#workspaces.set(projectId, workspace);
    }
    return workspace;
  }

  shown(projectId: ProjectId): Workspace | null {
    return this.#workspaces.get(projectId) ?? null;
  }

  workspaceOf(connectionId: ConnectionId): Workspace | null {
    const projectId = this.connection(connectionId)?.projectId;
    return (projectId && this.#workspaces.get(projectId)) || null;
  }

  homeOf(tabId: string): Workspace | null {
    for (const workspace of this.#workspaces.values())
      if (workspace.tabs.find(tabId)) return workspace;
    return null;
  }

  findTab(tabId: string): Tab | undefined {
    return this.homeOf(tabId)?.tabs.find(tabId);
  }

  allWorkspaces(): IterableIterator<Workspace> {
    return this.#workspaces.values();
  }

  showWorkspace(workspace: Workspace): void {
    this.workspace = workspace;
  }

  async selectProject(projectId: ProjectId): Promise<void> {
    if (projectId === this.projectId) return;
    this.workspace = this.workspaceFor(projectId);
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
      void this.connections.loadCatalog(connectionId);
      announcer.say(
        `New tabs will use ${this.connection(connectionId)?.name ?? "the selected connection"}. Open tabs keep their own target.`,
      );
    } catch (error) {
      this.report(error);
    }
  }

  /* ---------- providers ---------- */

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

  /**
   * The connection a prompt would read from: the visible tab's, else the project default. A
   * proposal does not count. Looking at a change is no reason to ask about its target.
   */
  get promptConnection(): Connection | null {
    const tab = this.tabs.active;
    const shown = tab && tab.kind !== "proposal" ? tab.connectionOf() : null;
    return this.connection(shown) ?? this.defaultConnection;
  }

  async refreshProviders(): Promise<void> {
    this.providersRefreshing = true;
    try {
      const response = await this.client.request({ kind: "listProviders", refresh: true });
      this.providers = response.providers;
    } catch (error) {
      this.report(error);
    } finally {
      this.providersRefreshing = false;
    }
  }

  /* ---------- startup and the link ---------- */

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
      this.connections.list = boot.connections;
      this.providers = boot.providers;
      const known = this.projects.some((p) => p.id === this.projectId);
      const projectId = known ? this.projectId : (this.projects[0]?.id ?? null);
      if (projectId) this.workspace = this.workspaceFor(projectId);
      this.access.programsAsk(boot.accessRequests);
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
    this.queries.dispose();
  }

  /**
   * Follows the link to the service. It passes through "connecting" on its way back, so that it
   * was lost is remembered until it is up again.
   */
  linkChanged(state: ConnectionState): void {
    if (state === "disconnected" && this.link === "connected") this.#linkLost = true;
    this.link = state;
    if (state !== "connected" || !this.#linkLost) return;
    this.#linkLost = false;
    void this.refetchAfterReconnect();
  }

  /**
   * The link to the service came back. Everything that may have changed is fetched again, and so
   * are the conversations this window holds.
   */
  async refetchAfterReconnect(): Promise<void> {
    if (this.phase !== "ready") {
      await this.start();
      return;
    }
    try {
      const boot = await this.client.request({ kind: "bootstrap" });
      this.projects = boot.projects;
      this.connections.list = boot.connections;
      this.providers = boot.providers;
      this.access.programsAsk(boot.accessRequests);
      void this.programs.reload();
      // Text that could not be stored while the link was down is stored now.
      const saved = Promise.allSettled(this.queries.all().map((tab) => tab.editor.save()));
      const settled = this.runner.settleAfterLostLink(this.queries.all());
      const [, conversationFailure] = await Promise.all([
        this.projectId ? this.#load(this.workspace, { connect: true }) : undefined,
        this.threads.reloadOpen(),
      ]);
      if (conversationFailure) this.workspace.loadError = toServiceError(conversationFailure);
      await Promise.all([saved, settled]);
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
    const stillWanted = (): boolean => load === workspace.loads;
    const results = await Promise.allSettled([
      this.queries.load(workspace, stillWanted),
      this.access.load(workspace, stillWanted),
      this.proposals.load(workspace, stillWanted),
      this.threads.load(workspace),
    ]);
    if (!stillWanted()) return;
    const failed = results.find((r): r is PromiseRejectedResult => r.status === "rejected");
    if (failed) workspace.loadError = toServiceError(failed.reason);
    const connections = this.connections.ofProject(projectId);
    const defaultId = this.projects.find((p) => p.id === projectId)?.defaultConnectionId ?? null;
    const target = connections.find((c) => c.id === defaultId) ?? connections[0] ?? null;
    if (target) void this.connections.loadCatalog(target.id);
    if (!options.connect) return;
    for (const connection of connections) {
      if (connection.status.kind === "disconnected" && connection.environment === "local")
        void this.connections.connect(connection.id);
    }
  }

  /* ---------- events ---------- */

  handle(event: ServiceEvent): void {
    switch (event.kind) {
      case "query":
        this.runner.runs.handle(event.event);
        break;
      case "agent":
        this.threads.handleAgent(event.event);
        break;
      case "connection":
        this.#connectionChanged(event.connection);
        break;
      case "project":
        this.projects = upsertById(this.projects, event.project);
        break;
      case "providers":
        this.providers = event.providers;
        break;
      case "connectionRemoved":
        this.#connectionRemoved(event.connectionId);
        break;
      case "artifact":
        this.queries.artifactChanged(event.artifact);
        break;
      case "artifactRequested":
        this.#artifactRequested(event.artifact);
        break;
      case "thread":
        this.threads.changed(event.thread);
        break;
      case "grant":
        this.access.grantChanged(event.grant);
        break;
      case "client":
        this.programs.changed(event.client);
        break;
      case "clientRemoved":
        this.programs.removed(event.clientId);
        break;
      case "proposal":
        this.proposals.changed(event.proposal);
        break;
      case "receipt":
        this.proposals.receiptChanged(event.receipt);
        break;
      default:
        assertNever(event, "service event");
    }
  }

  /**
   * A paired program asked to see this tab, and the host brings the window forward. Its project
   * comes to the front with it, also when the person had closed the tab.
   */
  #artifactRequested(artifact: Artifact): void {
    const projectId = this.connection(artifact.target.connectionId)?.projectId;
    if (!projectId) return;
    void this.selectProject(projectId);
    this.queries.openArtifact(this.workspace, artifact, true);
    this.workFocus.request();
    announcer.say(`Another program opened ${artifact.title}.`);
  }

  /** A connection was added, edited or reconnected. A new local one connects like the others do. */
  #connectionChanged(connection: Connection): void {
    const { fresh } = this.connections.changed(connection);
    if (
      fresh &&
      connection.projectId === this.projectId &&
      connection.environment === "local" &&
      connection.status.kind === "disconnected"
    ) {
      void this.connections.connect(connection.id);
    }
  }

  /**
   * The person removed a connection in the setup window. Threads and results stay readable, so
   * tabs that used it stay open with their SQL and say why they cannot run. Nothing on it can run.
   */
  #connectionRemoved(id: ConnectionId): void {
    const gone = this.connections.removed(id);
    if (!gone) return;
    for (const workspace of this.#workspaces.values()) {
      const cannotRun = this.queries.connectionRemoved(workspace, gone);
      this.threads.dropAttachments(workspace, cannotRun);
    }
    this.access.connectionRemoved(id, gone.name);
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
      this.report(error);
      return;
    }
    if (!this.setupOpener(address)) {
      this.railError = {
        code: "CAPABILITY_DISABLED",
        message: "Your browser blocked the setup tab. Allow pop-ups for this page and try again.",
      };
    }
  }
}
