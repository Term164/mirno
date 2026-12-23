import {
  toServiceError,
  type ClientId,
  type PairedClient,
  type ProjectId,
  type ServiceError,
} from "@mirno/contracts";
import type { StateHost } from "./host";
import { upsertById } from "./workspace.svelte";

/** The programs a person paired with Mirno. They are fetched when they are first shown. */
export class ProgramsState {
  readonly #host: Pick<StateHost, "client">;
  list = $state.raw<PairedClient[]>([]);
  /** Why no program can reach Mirno now. */
  unavailable = $state<string | null>(null);
  /** The service is waiting for the person to confirm a pairing natively. */
  pairing = $state(false);
  /** The last failure of loading, pairing or removing. */
  error = $state.raw<ServiceError | null>(null);
  #shown = false;

  constructor(host: Pick<StateHost, "client">) {
    this.#host = host;
  }

  async load(): Promise<void> {
    this.#shown = true;
    this.error = null;
    try {
      const response = await this.#host.client.request({ kind: "listClients" });
      this.list = response.clients;
      this.unavailable = response.unavailable;
    } catch (error) {
      this.error = toServiceError(error);
    }
  }

  /** Changes were missed while the link to the service was down. */
  async reload(): Promise<void> {
    if (this.#shown) await this.load();
  }

  /**
   * The service shows a native confirmation, and the answer can take as long as the person does.
   * Null when nothing was paired.
   */
  async pair(projectId: ProjectId, name: string): Promise<PairedClient | null> {
    this.pairing = true;
    this.error = null;
    try {
      const response = await this.#host.client.request({ kind: "pairClient", projectId, name });
      this.changed(response.client);
      return response.client;
    } catch (error) {
      this.error = toServiceError(error);
      return null;
    } finally {
      this.pairing = false;
    }
  }

  async remove(clientId: ClientId): Promise<boolean> {
    this.error = null;
    try {
      await this.#host.client.request({ kind: "removeClient", clientId });
      this.removed(clientId);
      return true;
    } catch (error) {
      this.error = toServiceError(error);
      return false;
    }
  }

  changed(client: PairedClient): void {
    this.list = upsertById(this.list, client);
  }

  removed(clientId: ClientId): void {
    this.list = this.list.filter((client) => client.id !== clientId);
  }
}
