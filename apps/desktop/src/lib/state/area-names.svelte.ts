import type { AreaName, ConnectionId } from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import { tableKey } from "../sql";
import type { StateHost } from "./host";

const NONE: readonly AreaName[] = [];

/** What people call the areas of the map, for each connection that was looked at. */
export class AreaNamesState {
  readonly #host: Pick<StateHost, "client" | "report">;
  readonly #names = new SvelteMap<ConnectionId, readonly AreaName[]>();
  readonly #asked = new Set<ConnectionId>();

  constructor(host: Pick<StateHost, "client" | "report">) {
    this.#host = host;
  }

  of(connectionId: ConnectionId): readonly AreaName[] {
    return this.#names.get(connectionId) ?? NONE;
  }

  /** Reads them once. Without them the areas go by the names of their tables. */
  async ensure(connectionId: ConnectionId): Promise<void> {
    if (this.#asked.has(connectionId)) return;
    this.#asked.add(connectionId);
    try {
      const { names } = await this.#host.client.request({ kind: "getAreaNames", connectionId });
      // Names that were given in the meantime are newer.
      if (!this.#names.has(connectionId)) this.#names.set(connectionId, names);
    } catch (error) {
      this.#asked.delete(connectionId);
      this.#host.report(error);
    }
  }

  /** Whether each of these names is the one in use. */
  has(connectionId: ConnectionId, names: readonly AreaName[]): boolean {
    const own = new Map(this.of(connectionId).map(({ table, name }) => [tableKey(table), name]));
    return names.every(({ table, name }) => own.get(tableKey(table)) === name);
  }

  /** Puts all names back to these, which the connection had before. */
  async restore(connectionId: ConnectionId, before: readonly AreaName[]): Promise<boolean> {
    const kept = new Set(before.map(({ table }) => tableKey(table)));
    const added = this.of(connectionId).filter(({ table }) => !kept.has(tableKey(table)));
    return this.give(connectionId, [...added.map(({ table }) => ({ table, name: "" })), ...before]);
  }

  /** Returns whether they were kept. */
  async give(connectionId: ConnectionId, names: AreaName[]): Promise<boolean> {
    if (names.length === 0) return true;
    try {
      const answer = await this.#host.client.request({ kind: "nameAreas", connectionId, names });
      this.#names.set(connectionId, answer.names);
      return true;
    } catch (error) {
      this.#host.report(error);
      return false;
    }
  }
}
