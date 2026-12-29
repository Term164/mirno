import type {
  Catalog,
  Connection,
  ConnectionId,
  DefinedObject,
  ObjectDefinition,
  ProjectId,
  ServiceError,
} from "@mirno/contracts";
import { ENVIRONMENT_RANK, toServiceError } from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import type { StateHost } from "./host";
import { LatestByKey } from "./latest";
import { upsertById } from "./workspace.svelte";

export interface CatalogState {
  status: "loading" | "ready" | "error";
  catalog: Catalog | null;
  error: ServiceError | null;
}

/** A project's connections from the safest target to the most serious, then in the service's order. */
export function connectionsOf(
  connections: readonly Connection[],
  projectId: ProjectId,
): Connection[] {
  return connections
    .filter((c) => c.projectId === projectId)
    .map((connection, order) => ({ connection, order }))
    .sort(
      (a, b) =>
        ENVIRONMENT_RANK[a.connection.environment] - ENVIRONMENT_RANK[b.connection.environment] ||
        a.order - b.order,
    )
    .map((entry) => entry.connection);
}

/** Every connection the window knows, and the table definitions read from them. */
export class ConnectionsState {
  readonly #host: Pick<StateHost, "client" | "report">;
  list = $state.raw<Connection[]>([]);
  readonly catalogs = new SvelteMap<ConnectionId, CatalogState>();
  readonly #reads = new LatestByKey<ConnectionId>();

  constructor(host: Pick<StateHost, "client" | "report">) {
    this.#host = host;
  }

  get(id: ConnectionId | null | undefined): Connection | null {
    return id ? (this.list.find((c) => c.id === id) ?? null) : null;
  }

  ofProject(projectId: ProjectId): Connection[] {
    return connectionsOf(this.list, projectId);
  }

  /**
   * A connection was added, edited or reconnected. Says whether it is new or has a new revision (`fresh`).
   * A new revision may have other tables behind it, so the cached definitions go.
   */
  changed(connection: Connection): { fresh: boolean } {
    const before = this.get(connection.id);
    this.list = upsertById(this.list, connection);
    const fresh = before === null || before.revision !== connection.revision;
    if (before && before.revision !== connection.revision) this.#forget(connection.id);
    // The tables of a new copy can differ. They are read again only where somebody looked at them.
    else if (before?.replacedAt !== connection.replacedAt && this.catalogs.has(connection.id))
      void this.loadCatalog(connection.id, true);
    return { fresh };
  }

  /** Forgets a connection and returns it, or null when it was not known. */
  removed(id: ConnectionId): Connection | null {
    const gone = this.get(id);
    this.list = this.list.filter((c) => c.id !== id);
    this.#forget(id);
    return gone;
  }

  async connect(connectionId: ConnectionId): Promise<void> {
    try {
      const response = await this.#host.client.request({ kind: "connect", connectionId });
      this.list = upsertById(this.list, response.connection);
      void this.loadCatalog(connectionId, true);
    } catch (error) {
      this.#host.report(error);
    }
  }

  async disconnect(connectionId: ConnectionId): Promise<void> {
    try {
      const response = await this.#host.client.request({ kind: "disconnect", connectionId });
      this.list = upsertById(this.list, response.connection);
    } catch (error) {
      this.#host.report(error);
    }
  }

  /** The table definitions that were read last, also while they are read again. */
  catalogOf(id: ConnectionId | null | undefined): Catalog | null {
    return id ? (this.catalogs.get(id)?.catalog ?? null) : null;
  }

  /**
   * For a view that shows the table definitions. They are read once. After a failure the person
   * tries again, so a view that is drawn again does not.
   */
  ensureCatalog(id: ConnectionId | null | undefined): void {
    if (this.get(id) && id && !this.catalogs.has(id)) void this.loadCatalog(id);
  }

  /**
   * Reads the table definitions of a connection. A refresh starts a new read, and the answer to an
   * older one, or to one for a connection that changed or went away, is dropped.
   */
  async loadCatalog(connectionId: ConnectionId, refresh = false): Promise<void> {
    const existing = this.catalogs.get(connectionId);
    if (existing?.status === "loading" && !refresh) return;
    if (existing?.status === "ready" && !refresh) return;
    const current = this.#reads.begin(connectionId);
    this.catalogs.set(connectionId, {
      status: "loading",
      catalog: existing?.catalog ?? null,
      error: null,
    });
    try {
      const response = await this.#host.client.request({
        kind: "getCatalog",
        connectionId,
        refresh,
      });
      if (!current()) return;
      this.catalogs.set(connectionId, { status: "ready", catalog: response.catalog, error: null });
    } catch (error) {
      if (!current()) return;
      this.catalogs.set(connectionId, {
        status: "error",
        catalog: existing?.catalog ?? null,
        error: toServiceError(error),
      });
    }
  }

  /** Reads the code of one view, function or trigger. It is not kept. */
  async definition(connectionId: ConnectionId, object: DefinedObject): Promise<ObjectDefinition> {
    const response = await this.#host.client.request({
      kind: "getDefinition",
      connectionId,
      object,
    });
    return response.definition;
  }

  #forget(connectionId: ConnectionId): void {
    this.#reads.invalidate(connectionId);
    this.catalogs.delete(connectionId);
  }
}
