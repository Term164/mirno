import {
  MirnoClient,
  MirnoError,
  assertNever,
  toServiceError,
  type Artifact,
  type Connection,
  type ConnectionId,
  type ContentStorage,
  type MenuAction,
  type Project,
  type ProjectId,
  type ServiceError,
  type ServiceEvent,
} from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import { prefs } from "../prefs.svelte";
import { TAB_BLOCKED, openSurfacePage } from "../surface-page";
import type { ConnectionState } from "../transport";
import { AccessState } from "./access.svelte";
import { AreaNamesState } from "./area-names.svelte";
import { Clock } from "./clock.svelte";
import { ConnectionsState } from "./connections.svelte";
import type { ErrorPlace, StateHost } from "./host";
import { HelpState } from "./help.svelte";
import { AgentProgramsState } from "./agent-programs.svelte";
import { ProgramsState } from "./programs.svelte";
import { ProvidersState } from "./providers.svelte";
import { ProposalsState } from "./proposals.svelte";
import { QueryRunner } from "./query-runner.svelte";
import { QueryTabs } from "./query-tabs.svelte";
import { RowFollower } from "./row-follower";
import { TableRows } from "./table-rows";
import type { Tab, TabLookup, TabSet } from "./tabs.svelte";
import { ThreadsState } from "./threads.svelte";
import { WorkspaceRegistry } from "./workspaces.svelte";
import { WelcomeState } from "./welcome.svelte";
import { Workspace, upsertById } from "./workspace.svelte";

export type Phase = "starting" | "ready" | "failed";

/** What the setup window opens with: a project to add to, or a connection to edit. */
interface SetupAddress {
  projectId: ProjectId | null;
  connectionId: ConnectionId | null;
  /** Lists the other databases of the server of that connection, to add some of them. */
  otherDatabases: boolean;
}

/** What the service can ask of the window itself. */
export interface WindowActions {
  /** Something was opened, and the person should see it without a pane over it. */
  showWork(): void;
  /** The person picked this in the menu bar of the system. */
  menu(action: MenuAction): void;
}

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
  /** Problem from an action in the project pane, such as renaming a thread, shown inline. */
  railError = $state.raw<ServiceError | null>(null);

  readonly providers: ProvidersState;
  readonly clock = new Clock();
  readonly registry: WorkspaceRegistry;
  readonly connections: ConnectionsState;
  readonly areaNames: AreaNamesState;
  readonly threads: ThreadsState;
  readonly queries: QueryTabs;
  readonly runner: QueryRunner;
  readonly tables: TableRows;
  readonly rows: RowFollower;
  readonly access: AccessState;
  readonly programs: ProgramsState;
  readonly agentPrograms: AgentProgramsState;
  readonly proposals: ProposalsState;
  readonly help: HelpState;
  readonly welcome: WelcomeState;
  /** What a tab asks of the window to describe itself. */
  readonly tabLookup: TabLookup = {
    connection: (id) => this.connection(id),
    proposal: (id) => this.proposals.find(id),
  };
  /** Shows a second window once the service agreed. Replaced in tests. */
  pageOpener: typeof openSurfacePage = openSurfacePage;
  #unsubscribe: (() => void) | null = null;
  #linkLost = false;
  #window: WindowActions | null = null;
  /** Picked in the menu bar before the window was there to do it. */
  #picked: MenuAction | null = null;

  constructor(client: MirnoClient) {
    this.client = client;
    this.registry = new WorkspaceRegistry((id) => this.connection(id)?.projectId);
    this.providers = new ProvidersState(this);
    this.connections = new ConnectionsState(this);
    this.areaNames = new AreaNamesState(this);
    this.access = new AccessState(this);
    this.programs = new ProgramsState(this);
    this.agentPrograms = new AgentProgramsState(this, (provider) => this.providers.patch(provider));
    this.proposals = new ProposalsState(this);
    this.help = new HelpState(this);
    this.welcome = new WelcomeState(this);
    this.runner = new QueryRunner(this);
    this.queries = new QueryTabs(this, this.runner);
    this.tables = new TableRows(this);
    this.rows = new RowFollower(this);
    this.threads = new ThreadsState(this);
  }

  /** The window is there now. Returns what to call when it goes. */
  attachWindow(window: WindowActions): () => void {
    this.#window = window;
    const picked = this.#picked;
    this.#picked = null;
    if (picked) window.menu(picked);
    return () => {
      if (this.#window === window) this.#window = null;
    };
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

  /** The current connection of the project: for the Explorer, for new tabs and for questions. */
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

  report(error: unknown, place: ErrorPlace = "rail"): void {
    const detail = toServiceError(error);
    switch (place) {
      case "rail":
        this.railError = detail;
        return;
      case "agent":
        this.threads.composer.error = detail;
        return;
      default:
        assertNever(place, "error place");
    }
  }

  /* ---------- projects shown so far ---------- */

  /** The project in front, with its tabs and lists. */
  get workspace(): Workspace {
    return this.registry.front;
  }

  set workspace(workspace: Workspace) {
    this.registry.front = workspace;
  }

  workspaceFor(projectId: ProjectId): Workspace {
    return this.registry.of(projectId);
  }

  shown(projectId: ProjectId): Workspace | null {
    return this.registry.shown(projectId);
  }

  workspaceOf(connectionId: ConnectionId): Workspace | null {
    return this.registry.ofConnection(connectionId);
  }

  homeOf(tabId: string): Workspace | null {
    return this.registry.homeOf(tabId);
  }

  findTab(tabId: string): Tab | undefined {
    return this.registry.findTab(tabId);
  }

  allWorkspaces(): IterableIterator<Workspace> {
    return this.registry.all();
  }

  showWorkspace(workspace: Workspace): void {
    this.workspace = workspace;
  }

  async selectProject(projectId: ProjectId): Promise<void> {
    if (projectId === this.projectId) return;
    this.workspace = this.workspaceFor(projectId);
    // A connection the person disconnected stays that way when they come back.
    await this.#load(this.workspace, { connect: !this.workspace.loads.used });
  }

  /** Makes a connection the current one. Open tabs keep theirs. */
  async chooseConnection(connectionId: ConnectionId): Promise<void> {
    if (!this.projectId) return;
    const { workspace } = this;
    const front = workspace.tabs.activeId;
    try {
      const response = await this.client.request({
        kind: "setDefaultConnection",
        projectId: this.projectId,
        connectionId,
      });
      this.projects = this.projects.map((p) =>
        p.id === response.project.id ? response.project : p,
      );
      // The person may have gone on to another tab, which has a connection of its own.
      if (workspace.tabs.activeId === front) workspace.tabs.askAbout(connectionId);
      void this.connections.loadCatalog(connectionId);
      announcer.say(
        `Questions, new tabs and the Explorer now use ${this.connection(connectionId)?.name ?? "the selected connection"}. Open tabs keep theirs.`,
      );
    } catch (error) {
      this.report(error);
    }
  }

  /**
   * The connection a prompt would read from: the one the person picked since the tab in front came
   * there, else the one of that tab, else the current one. The pane shows it and the message goes
   * to it.
   */
  get promptConnection(): Connection | null {
    return (
      this.connection(
        this.tabs.askedAbout ?? this.tabs.active?.promptConnectionOf(this.tabLookup),
      ) ?? this.defaultConnection
    );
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
      this.help.publicPages = boot.publicPages;
      this.contentStorage = boot.contentStorage;
      this.projects = boot.projects;
      this.connections.list = boot.connections;
      this.providers.list = boot.providers;
      const known = this.projects.some((p) => p.id === this.projectId);
      const projectId = known ? this.projectId : (this.projects[0]?.id ?? null);
      if (projectId) this.workspace = this.workspaceFor(projectId);
      this.access.programsAsk(boot.accessRequests);
      this.welcome.started();
      this.phase = "ready";
      this.clock.start();
      if (boot.publicPages && prefs.checkForUpdates) void this.help.check({ quietly: true });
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

  dispose(): void {
    this.#unsubscribe?.();
    this.#unsubscribe = null;
    this.clock.stop();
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
      this.providers.list = boot.providers;
      this.access.programsAsk(boot.accessRequests);
      void this.programs.reload();
      // Text that could not be stored while the link was down is stored now.
      const saved = Promise.allSettled(this.queries.all().map((tab) => tab.editor.save()));
      const settled = this.runner.settleAfterLostLink(this.queries.all());
      const [, conversationFailure] = await Promise.all([
        this.projectId ? this.#load(this.workspace, { connect: true }) : undefined,
        this.threads.conversations.reloadOpen(),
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
    const stillWanted = workspace.loads.begin();
    workspace.loadError = null;
    const results = await Promise.allSettled([
      this.queries.load(workspace, stillWanted),
      this.access.load(workspace, stillWanted),
      this.proposals.load(workspace, stillWanted),
      this.threads.list.load(workspace, stillWanted),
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
        this.connectionChanged(event.connection);
        break;
      case "project":
        this.projects = upsertById(this.projects, event.project);
        // A window that had none to show takes the first one.
        if (!this.projectId) void this.selectProject(event.project.id);
        break;
      case "providers":
        this.providers.list = event.providers;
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
      case "connectionRequested":
        void this.#connectionRequested(event.connection);
        break;
      case "thread":
        this.threads.list.changed(event.thread);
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
      case "menu":
        if (this.#window) this.#window.menu(event.action);
        else this.#picked = event.action;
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
    this.#window?.showWork();
    announcer.say(`Another program opened ${artifact.title}.`);
  }

  /** The person chose in the setup window to go on with this connection. It becomes the current one. */
  async #connectionRequested({ id, projectId }: Connection): Promise<void> {
    await this.selectProject(projectId);
    // They may have gone on to another project while this one was loading.
    if (this.projectId !== projectId) return;
    this.#window?.showWork();
    await this.chooseConnection(id);
  }

  /** A connection was added, edited or reconnected. A new local one connects like the others do. */
  connectionChanged(connection: Connection): void {
    const known = this.connection(connection.id) !== null;
    const { fresh } = this.connections.changed(connection);
    if (!known) this.welcome.connected(connection);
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
    for (const workspace of this.registry.all()) {
      const cannotRun = this.queries.connectionRemoved(workspace, gone);
      this.threads.composer.dropAttachments(workspace, cannotRun);
    }
    this.access.connectionRemoved(id, gone.name);
    announcer.say(
      `${gone.name} was removed. Tabs that used it stay open to read, and nothing can run on it.`,
    );
  }

  /** Opens the settings of a connection the person added. The samples have none. */
  openConnectionSettings({ id, projectId }: Connection): Promise<void> {
    return this.openSetup({ projectId, connectionId: id });
  }

  /** Opens the setup window, and says in the project pane when that does not work. */
  async openSetup(target: Partial<SetupAddress> = {}): Promise<void> {
    const problem = await this.trySetup(target);
    if (problem) this.report(problem);
  }

  /**
   * Asks the service to open the setup window. On the desktop the host opens it. Returns what was
   * in the way.
   */
  async trySetup(target: Partial<SetupAddress> = {}): Promise<ServiceError | null> {
    const address = {
      projectId: target.projectId ?? null,
      connectionId: target.connectionId ?? null,
      otherDatabases: target.otherDatabases ?? false,
    };
    try {
      await this.client.request({ kind: "openSetup", ...address });
    } catch (error) {
      return toServiceError(error);
    }
    const page = { ...address, otherDatabases: address.otherDatabases ? "true" : null };
    return this.pageOpener("setup", page) ? null : TAB_BLOCKED;
  }
}
