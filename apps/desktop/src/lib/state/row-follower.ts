import type { CatalogTable, ConnectionId, FoundRows, RowLink } from "@mirno/contracts";
import { tableKey } from "../sql";
import { leadsNowhere, linksOf, readFirst, type Link } from "../follow/links";
import { failed, RowStep, type RowPlace } from "../follow/step.svelte";
import type { StateHost } from "./host";
import { RowTab } from "./tabs.svelte";

type RowFollowerHost = Pick<
  StateHost,
  "client" | "connection" | "connections" | "findTab" | "queries" | "runner" | "workspace"
>;

/** Walks from one row to the rows it is connected to. Each read is one of the person. */
export class RowFollower {
  readonly #host: RowFollowerHost;

  constructor(host: RowFollowerHost) {
    this.#host = host;
  }

  /** Opens a row of a result. A connection has one such tab, which starts a new way. */
  open(connectionId: ConnectionId, place: RowPlace, table: CatalogTable): void {
    const tab = this.#host.workspace.tabs.open(new RowTab(connectionId));
    tab.start(new RowStep(table, place, null));
  }

  /** Goes on to one of the rows that were found. */
  go(tab: RowTab, found: Pick<FoundRows, "resultId" | "table" | "columns" | "rows">, row: number) {
    const table = this.#tables(tab).find((one) => tableKey(one) === tableKey(found.table));
    const cells = found.rows[row];
    if (!table || !cells) return;
    const { resultId, columns } = found;
    tab.go(new RowStep(table, { resultId, row }, { columns, cells }));
  }

  /**
   * Reads the row in the middle and what is quick to read about it, one after another. It ends when
   * the person has gone on, and begins again where it was when they come back.
   */
  async read(tab: RowTab): Promise<void> {
    const step = tab.here;
    if (!step || step.busy) return;
    step.busy = true;
    try {
      if (step.own === null && this.#wanted(tab, step)) await this.readRow(step);
      for (const link of readFirst(linksOf(this.#tables(tab), step.table))) {
        if (!this.#wanted(tab, step) || !step.shown) return;
        const { columns, cells } = step.shown;
        if (step.links.has(link.id) || leadsNowhere(link, step.table, columns, cells)) continue;
        await this.look(step, link);
      }
    } finally {
      step.busy = false;
    }
  }

  /** Reads the row itself as a whole. From then on its links are followed from that. */
  async readRow(step: RowStep): Promise<void> {
    step.own = { kind: "reading" };
    try {
      const found = await this.#follow(step.place, null);
      if (found.rows.length > 0) step.place = { resultId: found.resultId, row: 0 };
      step.own = { kind: "read", found };
    } catch (error) {
      step.own = failed(error);
    }
  }

  /** Reads the rows at the other end of a foreign key. */
  async look(step: RowStep, link: Link): Promise<void> {
    if (step.links.get(link.id)?.kind === "reading") return;
    step.links.set(link.id, { kind: "reading" });
    try {
      step.links.set(link.id, { kind: "read", found: await this.#follow(step.place, link.link) });
    } catch (error) {
      step.links.set(link.id, failed(error));
    }
  }

  /** Runs the statement that gave these rows in a tab of its own, for all of them. */
  async openAsTable(tab: RowTab, { sql, table }: Pick<FoundRows, "sql" | "table">): Promise<void> {
    const { connectionId } = tab;
    const { queries, runner } = this.#host;
    const opened = await queries.newQueryTab({
      connectionId,
      sql,
      title: table.name,
      focus: false,
    });
    if (!opened) return;
    opened.sqlView.folded = true;
    await runner.run(opened);
  }

  #tables(tab: RowTab): readonly CatalogTable[] {
    return this.#host.connections.catalogOf(tab.connectionId)?.tables ?? [];
  }

  /** Whether the person still looks at this row, and the database can be asked. */
  #wanted(tab: RowTab, step: RowStep): boolean {
    const connected = this.#host.connection(tab.connectionId)?.status.kind === "connected";
    return connected && tab.here === step && this.#host.findTab(tab.id) === tab;
  }

  async #follow({ resultId, row }: RowPlace, link: RowLink | null): Promise<FoundRows> {
    return (await this.#host.client.request({ kind: "followRow", resultId, row, link })).found;
  }
}
