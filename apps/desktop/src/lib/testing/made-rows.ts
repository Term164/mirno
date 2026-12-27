import type { CatalogColumn, CatalogTable, Cell } from "@mirno/contracts";
import {
  accountsDataset,
  eventsDataset,
  ledgerDataset,
  signupDataset,
  textCell,
  type Dataset,
} from "./lumen";

const ROWS = 40;
/** How many rows of a table others point at, so that each of them gets several. */
const POINTED_AT = 8;
/** One of so many values that may be missing is. */
const MISSING_EVERY = 5;
const NAMES = ["Harbour", "Lantern", "Meadow", "Quarry", "Willow", "Ember", "Juniper", "Tide"];

/** A number that looks picked at random and is the same every time. */
function spread(...parts: readonly (string | number)[]): number {
  let hash = 7;
  for (const char of parts.join(":")) hash = Math.imul(hash ^ char.charCodeAt(0), 0x5bd1e995);
  hash ^= hash >>> 13;
  hash = Math.imul(hash, 0x5bd1e995);
  return (hash ^ (hash >>> 15)) >>> 0;
}

const day = (at: number): string => String(1 + (at % 28)).padStart(2, "0");

/** The rows of made-up tables: written ones for a few of Lumen, and invented ones for the rest. */
export class MadeRows {
  readonly #tables: readonly CatalogTable[];
  readonly #written: ReadonlyMap<string, () => Dataset>;

  constructor(tables: readonly CatalogTable[], accountRows: number) {
    this.#tables = tables;
    this.#written = new Map([
      ["core.accounts", () => accountsDataset(accountRows)],
      ["core.events", eventsDataset],
      ["core.ledger_entries", ledgerDataset],
      ["core.signup_comparison", () => signupDataset("")],
    ]);
  }

  of(table: CatalogTable): Dataset {
    const written = this.#written.get(`${table.schema}.${table.name}`);
    if (written) return written();
    return {
      columns: table.columns.map(({ name, columnType, databaseType }) => ({
        id: name,
        name,
        type: columnType,
        databaseType,
      })),
      rows: Array.from({ length: ROWS }, (_, at) =>
        table.columns.map((column) => this.#value(table, column, at)),
      ),
    };
  }

  #value(table: CatalogTable, column: CatalogColumn, at: number): Cell {
    const key = table.foreignKeys.find(({ columns }) => columns.includes(column.name));
    const pick = spread(table.name, column.name, at);
    if (key) {
      if (column.nullable && (pick >>> 8) % MISSING_EVERY === 0) return { t: "null" };
      const other = this.#tables.find(({ name }) => name === key.referencedTable);
      const named = key.referencedColumns[key.columns.indexOf(column.name)];
      const target = other?.columns.find(({ name }) => name === named);
      if (other && target) return this.#existing(other, target, pick);
    }
    if (column.columnType === "int") return { t: "int", v: String(at + 1) };
    if (column.columnType === "bool") return { t: "bool", v: pick % 2 === 0 };
    if (column.name.endsWith("_at")) return textCell(`2026-11-${day(pick)} 09:30:00`);
    return textCell(`${NAMES[pick % NAMES.length]} ${at + 1}`);
  }

  /** The value of a column in one of the first rows of a table, so that a few get several. */
  #existing(table: CatalogTable, column: CatalogColumn, pick: number): Cell {
    const written = this.#written.get(`${table.schema}.${table.name}`)?.();
    if (!written) return this.#value(table, column, pick % POINTED_AT);
    const at = written.columns.findIndex(({ name }) => name === column.name);
    return written.rows[pick % POINTED_AT]?.[at] ?? { t: "null" };
  }
}
