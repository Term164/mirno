import type { CatalogColumn, CatalogTable, Dialect } from "@mirno/contracts";
import { expect, it } from "vitest";
import { FIRST_LOOK, writeLook, type TableLook } from "./table-look";
import { lumenTables } from "./testing/lumen";

/**
 * Looks at the sample table accounts, with the ids that a database has to answer. The statements
 * go to a file that `crates/bridge/tests/engines.rs` runs on each engine. After a change here, or
 * to how a statement is written, run this file with `-u` and then `pnpm test:servers`.
 */
const LOOKS: { name: string; look: Partial<TableLook>; ids: number[] }[] = [
  { name: "the first page", look: {}, ids: [1, 2, 3] },
  { name: "a later page", look: { offset: 1039 }, ids: [1040, 1041] },
  {
    name: "from the end",
    look: { order: { column: "id", direction: "desc" } },
    ids: [1041, 1040, 1039],
  },
  {
    name: "one column, whatever the case",
    look: { filter: { text: "USER0104", column: "email" } },
    ids: [1040, 1041],
  },
  { name: "any column", look: { filter: { text: "user01040@", column: null } }, ids: [1040] },
  { name: "a percent sign is itself", look: { filter: { text: "%", column: null } }, ids: [] },
  { name: "so is a line", look: { filter: { text: "r_1040@", column: "email" } }, ids: [] },
  { name: "and what marks them", look: { filter: { text: "!'\\", column: null } }, ids: [] },
  {
    name: "sorted by a column where many are the same, then by the key",
    look: { order: { column: "is_test", direction: "desc" } },
    ids: [104, 118, 150],
  },
  {
    name: "a later page of a sorted table",
    look: { order: { column: "country", direction: "asc" }, offset: 3 },
    ids: [24, 30, 35],
  },
  {
    name: "filtered and sorted",
    look: {
      filter: { text: "qa.", column: "email" },
      order: { column: "country", direction: "desc" },
    },
    ids: [542, 150, 203],
  },
];

const SCHEMAS: Record<Dialect, string> = {
  sqlite: "main",
  postgres: "core",
  mysql: "lumen_production",
};

it("writes the statements that the engines are tested with", async () => {
  const accounts = lumenTables().find((table) => table.name === "accounts")!;
  const names = accounts.columns.map((column: CatalogColumn) => column.name);
  expect(names).toContain("recovery_code");
  const cases = LOOKS.map(({ name, look, ids }) => {
    const written = (dialect: Dialect) => {
      const table: CatalogTable = { ...accounts, schema: SCHEMAS[dialect] };
      return writeLook(dialect, table, { ...FIRST_LOOK, limit: 3, ...look });
    };
    return {
      name,
      ids,
      statements: {
        sqlite: written("sqlite"),
        postgres: written("postgres"),
        mysql: written("mysql"),
      },
    };
  });
  await expect(`${JSON.stringify(cases, null, 2)}\n`).toMatchFileSnapshot(
    "../../../../tests/table-looks.json",
  );
});
