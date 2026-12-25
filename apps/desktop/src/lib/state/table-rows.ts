import type { CatalogTable, Connection, ConnectionId } from "@mirno/contracts";
import type { ChangeSince } from "../rules/stale";
import { sameStatement, tableKey } from "../sql";
import {
  FIRST_LOOK,
  isPart,
  pagerOf,
  readLook,
  writeLook,
  type LookStatement,
  type Pager,
  type TableLook,
  type TableTab,
} from "../table-look";
import type { StateHost } from "./host";
import type { QueryTab } from "./tabs.svelte";

type TableRowsHost = Pick<
  StateHost,
  "connection" | "connections" | "queries" | "runner" | "workspace"
>;

/** Query tabs that show the rows of one table: opening them, and reading other rows into them. */
export class TableRows {
  readonly #host: TableRowsHost;
  /** Tables whose tab is on its way. A double click asks for the same one twice. */
  readonly #opening = new Set<string>();
  /** The last change after which the rows of a tab were read again by themselves. */
  readonly #readAfter = new WeakMap<QueryTab, string>();

  constructor(host: TableRowsHost) {
    this.#host = host;
  }

  /**
   * The table a statement of this tab shows the rows of. Null for SQL that someone wrote, and until
   * the index of the connection is here.
   */
  tableOf(tab: QueryTab, statement: LookStatement): TableTab | null {
    const catalog = this.#host.connections.catalogOf(tab.connectionId);
    const dialect = this.#host.connection(tab.connectionId)?.dialect;
    return catalog && dialect ? readLook(dialect, catalog.tables, statement) : null;
  }

  /**
   * The table and page in view when they are only some of its rows, so that sorting, filtering and
   * paging have to ask the database again.
   */
  partIn(tab: QueryTab): { shown: TableTab; pager: Pager } | null {
    const { shown: version } = tab;
    const summary = tab.shownResult?.summary;
    if (!version || !summary || tab.removed) return null;
    if (!tab.replacing && !sameStatement(version.sql, tab.sql)) return null;
    const shown = this.tableOf(tab, version);
    const size = { rows: summary.rows, truncated: summary.truncated !== null };
    if (!shown || !isPart(shown.look, size)) return null;
    return { shown, pager: pagerOf(shown, size) };
  }

  /** Shows other rows of the table: another page, sorted, or only some. */
  async look(tab: QueryTab, table: CatalogTable, look: TableLook): Promise<void> {
    const dialect = this.#host.connection(tab.connectionId)?.dialect;
    if (dialect) await this.#host.runner.replaceRows(tab, writeLook(dialect, table, look));
  }

  /**
   * Shows the rows of a table as they are after a change. Rows that SQL of a person gave, or that
   * are being edited, stay as they were read, and a notice says so.
   */
  readAgainAfter(tab: QueryTab, change: ChangeSince): void {
    const { shown: version, shownResult: result } = tab;
    const connected = this.#host.connection(tab.connectionId)?.status.kind === "connected";
    if (!version || tab.busy || !connected) return;
    if (result?.status !== "ready" || result.cells.edits.count > 0) return;
    // Once for each change, also when the clock of the server is ahead.
    if (this.#readAfter.get(tab) === change.at || !sameStatement(version.sql, tab.sql)) return;
    const shown = this.tableOf(tab, version);
    if (!shown) return;
    this.#readAfter.set(tab, change.at);
    void this.look(tab, shown.table, shown.look);
  }

  /**
   * Shows the first rows of a table, with the SQL on one line above them. The tab that already shows
   * rows of the table comes to the front. Otherwise a new one opens and runs, which is a read like
   * any other.
   */
  async open(connection: Pick<Connection, "id" | "dialect">, table: CatalogTable): Promise<void> {
    const { tabs } = this.#host.workspace;
    const open = tabs.queryTabs().find((tab) => {
      if (tab.connectionId !== connection.id) return false;
      const shown = this.tableOf(tab, tab);
      return shown !== null && tableKey(shown.table) === tableKey(table);
    });
    if (open) tabs.activeId = open.id;
    const { sql } = writeLook(connection.dialect, table, FIRST_LOOK);
    const tab = open ?? (await this.#newTab(connection.id, sql, table.name));
    if (!tab) return;
    tab.sqlView.folded = true;
    if (tab.versions.length === 0 && !tab.busy) await this.#host.runner.run(tab);
  }

  /** `null` when it could not be opened, or when the same one is being opened already. */
  async #newTab(connectionId: ConnectionId, sql: string, title: string): Promise<QueryTab | null> {
    const key = `${connectionId}\n${sql}`;
    if (this.#opening.has(key)) return null;
    this.#opening.add(key);
    try {
      return await this.#host.queries.newQueryTab({ connectionId, sql, title, focus: false });
    } finally {
      this.#opening.delete(key);
    }
  }
}
