import {
  defaults,
  type AccessRequest,
  type AreaName,
  type Artifact,
  type CatalogTable,
  type Cell,
  type Connection,
  type ContentStorage,
  type Grant,
  type HelpPlace,
  type Message,
  type PairedClient,
  type Project,
  type Proposal,
  type Provider,
  type QueryParam,
  type Receipt,
  type Request,
  type SavedQuery,
  type ServiceEvent,
  type Target,
  type ThreadSummary,
} from "@mirno/contracts";
import { lumenConnections, lumenTables, noCapabilitiesYet } from "../lumen";
import type { FoundResult, Wanted } from "./follow";
import { Failure, notFound } from "./failure";

/** The version this service says it has. */
export const FIXTURE_VERSION = "0.1.0-fixture";

/** Knobs that make timing deterministic in tests and visible in the gallery. */
export interface MemoryOptions {
  /** Delay between streamed batches. */
  streamDelayMs: number;
  /** How long the simulated native confirmation takes. */
  confirmDelayMs: number;
  /** What the person does in the native dialog. */
  confirmChoice: "allow" | "cancel";
  /**
   * Whether an agent whose rows leave the device asks for a local database, as the service has it.
   * Left out, the window starts as if that had been allowed.
   */
  asksOnLocal: boolean;
  /** Rows in the table accounts. More than one look at a table shows them in pages. */
  accountRows: number;
  /** Delay between streamed agent words. */
  agentDelayMs: number;
  /** Emit query events before the runArtifact response, as a fast service might. */
  eventsBeforeResponse: boolean;
}

export const defaultMemoryOptions: MemoryOptions = {
  streamDelayMs: defaults.simulator.chunkDelayMs,
  confirmDelayMs: defaults.memoryService.confirmDelayMs,
  confirmChoice: "allow",
  asksOnLocal: false,
  accountRows: 240,
  agentDelayMs: defaults.memoryService.agentDelayMs,
  eventsBeforeResponse: false,
};

export interface MemorySeed {
  projects: Project[];
  connections: Connection[];
  providers: Provider[];
  threads?: ThreadSummary[];
  messages?: Record<string, Message[]>;
  artifacts?: Artifact[];
  saved?: SavedQuery[];
  grants?: Grant[];
  proposals?: Proposal[];
  receipts?: Receipt[];
  clients?: PairedClient[];
  /** Open questions of paired programs. */
  accessRequests?: AccessRequest[];
  /** The version of the newest release. With one, the pages of Mirno on the web are public. */
  newestRelease?: string;
  /** Whether everyone can open the repository. What the settings say, unless a test says it. */
  publicPages?: boolean;
  /** What every database holds, instead of the tables of Lumen. */
  tables?: CatalogTable[];
  /** Result pages for versions that already ran. */
  results?: Record<string, Cell[][][]>;
}

/** What the in-memory service knows, with the lookups every part of it needs. */
export class MemoryState {
  readonly options: MemoryOptions;
  readonly listeners = new Set<(event: ServiceEvent) => void>();
  contentStorage: ContentStorage = { kind: "kept" };
  publicPages: boolean = defaults.product.repository.public;
  newestRelease: string | null = null;
  /** What was opened outside the window. */
  readonly opened: HelpPlace[] = [];
  projects: Project[];
  connections: Connection[];
  providers: Provider[];
  /** Where the simulated Mirno finds the program of each agent. */
  readonly foundPrograms: ReadonlyMap<string, string | null>;
  threads: ThreadSummary[];
  messages: Map<string, Message[]>;
  artifacts: Map<string, Artifact>;
  /** Tabs the person closed. They are not listed and cannot run until they are opened again. */
  readonly closedArtifacts = new Set<string>();
  saved: SavedQuery[];
  grants: Grant[];
  proposals: Proposal[];
  receipts: Receipt[];
  clients: PairedClient[];
  readonly results = new Map<string, Cell[][][]>();
  /** Results of rows that a person followed. No tab has them. */
  readonly found = new Map<string, FoundResult>();
  /** The statements that following a row gave, and which rows each is for. */
  readonly statements = new Map<string, Wanted>();
  readonly tables: CatalogTable[];
  /** Whether the tables are not those of Lumen. */
  readonly ownTables: boolean;
  /** What a person calls the areas of the map of each connection. */
  readonly areaNames = new Map<string, AreaName[]>();
  /** Requests received, for assertions. */
  readonly log: Request[] = [];
  #next = 0;

  constructor(seed: MemorySeed, options: Partial<MemoryOptions> = {}) {
    this.options = { ...defaultMemoryOptions, ...options };
    if (seed.publicPages !== undefined) this.publicPages = seed.publicPages;
    if (seed.newestRelease !== undefined) {
      this.publicPages = true;
      this.newestRelease = seed.newestRelease;
    }
    this.projects = seed.projects;
    this.tables = seed.tables ?? lumenTables();
    this.ownTables = seed.tables !== undefined;
    this.connections = seed.connections;
    this.providers = seed.providers;
    this.foundPrograms = new Map(seed.providers.map((p) => [p.id, p.program?.path ?? null]));
    this.threads = seed.threads ?? [];
    this.messages = new Map(Object.entries(seed.messages ?? {}));
    this.artifacts = new Map((seed.artifacts ?? []).map((a) => [a.id, a]));
    this.saved = seed.saved ?? [];
    this.grants = seed.grants ?? [];
    this.proposals = seed.proposals ?? [];
    this.receipts = seed.receipts ?? [];
    this.clients = seed.clients ?? [];
    for (const [key, pages] of Object.entries(seed.results ?? {})) this.results.set(key, pages);
  }

  id(prefix: string): string {
    this.#next += 1;
    return `${prefix}_${this.#next}`;
  }

  emit(event: ServiceEvent): void {
    for (const listener of [...this.listeners]) listener(event);
  }

  /** Drops the rows of a result, so reading them answers that they expired. */
  expire(resultId: string): void {
    this.results.delete(resultId);
  }

  connectionOf(id: string): Connection {
    const found = this.connections.find((c) => c.id === id);
    if (!found)
      throw new Failure({ code: "NOT_FOUND", message: "That connection does not exist." });
    return found;
  }

  /** The sample shop, made the first time. Its tables are those of every connection here. */
  sampleConnection(): Connection {
    const { name, fileName, projectName } = defaults.sample;
    const there = this.connections.find((c) => c.endpoint === fileName);
    if (there) return there;
    const own = this.projects.filter((p) => !p.sampleData);
    let project = own.find((p) => !this.connections.some((c) => c.projectId === p.id));
    if (!project) {
      project = {
        id: this.id("prj"),
        name: own.length > 0 ? name : projectName,
        defaultConnectionId: null,
        sampleData: false,
      };
      this.projects = [...this.projects, project];
      this.emit({ kind: "project", project });
    }
    const connection: Connection = {
      ...lumenConnections()[0]!,
      id: this.id("con"),
      projectId: project.id,
      name,
      revision: 1,
      environment: "local",
      agentReads: "ask",
      endpoint: fileName,
      userDefined: true,
      status: { kind: "disconnected" },
      capabilities: noCapabilitiesYet,
    };
    this.connections = [...this.connections, connection];
    this.emit({ kind: "connection", connection });
    const home = { ...project, defaultConnectionId: connection.id };
    this.projects = this.projects.map((p) => (p.id === home.id ? home : p));
    this.emit({ kind: "project", project: home });
    return connection;
  }

  targetOf(connection: Connection): Target {
    return {
      projectId: connection.projectId,
      connectionId: connection.id,
      revision: connection.revision,
      database: connection.database,
      ...(connection.schema ? { schema: connection.schema } : {}),
    };
  }

  artifactOf(id: string): Artifact {
    const found = this.artifacts.get(id);
    if (!found) throw notFound("tab");
    return found;
  }

  putArtifact(artifact: Artifact): Artifact {
    this.artifacts.set(artifact.id, artifact);
    this.emit({ kind: "artifact", artifact });
    return artifact;
  }

  createArtifact(
    connectionId: string,
    threadId: string | null,
    title: string,
    sql: string,
    params: QueryParam[],
    copiedFrom: string | null = null,
  ): Artifact {
    const connection = this.connectionOf(connectionId);
    return this.putArtifact({
      id: this.id("art"),
      threadId,
      title,
      target: this.targetOf(connection),
      copiedFrom,
      draftSql: sql,
      draftParams: params,
      versions: [],
      updatedAt: new Date().toISOString(),
    });
  }
}
