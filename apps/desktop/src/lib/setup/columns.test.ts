import { defaults, type FoundTable } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { FOUND_TABLES, passedReport } from "../testing/setup-memory";
import { existing, fill, open } from "../testing/setup-harness";

const names = (columns: readonly { table: string; column: string }[]) =>
  columns.map(({ table, column }) => `${table}.${column}`);

async function found(tables: FoundTable[] | null = FOUND_TABLES) {
  const { state } = await open({ reports: [passedReport({ tables })] });
  fill(state);
  await state.check();
  return state;
}

describe("the columns hidden from agents", () => {
  it("starts a new connection with the ones that read like secrets", async () => {
    const state = await found();
    state.columns.suggest();
    expect(names(state.values.restricted)).toEqual([
      "accounts.password_hash",
      "accounts.recovery_code",
    ]);
  });

  it("keeps what the person took off, also when the step is shown again", async () => {
    const state = await found();
    state.columns.suggest();
    state.columns.toggle({ table: "accounts", column: "recovery_code" });
    state.columns.suggest();
    expect(names(state.values.restricted)).toEqual(["accounts.password_hash"]);
    // The row stays, so the choice can be taken back.
    expect(names(state.columns.listed)).toContain("accounts.recovery_code");
  });

  it("starts over for another database", async () => {
    const { state } = await open({
      reports: [
        passedReport(),
        passedReport({
          tables: [{ name: "keys", columns: [{ name: "api_key", looksSensitive: true }] }],
        }),
      ],
    });
    fill(state);
    await state.check();
    state.columns.suggest();
    state.values.database = "other";
    expect(state.tables).toBeNull();
    await state.check();
    state.columns.suggest();
    expect(names(state.values.restricted)).toEqual(["keys.api_key"]);
  });

  it("suggests no more than a connection can hide", async () => {
    const most = defaults.setup.restrictedColumnsMax;
    const columns = Array.from({ length: most + 1 }, (_, i) => ({
      name: `token_${i}`,
      looksSensitive: true,
    }));
    const state = await found([{ name: "vault", columns }]);
    state.columns.suggest();
    expect(state.values.restricted).toHaveLength(most);
    expect(state.columns.full).toBe(true);
    state.columns.toggle({ table: "vault", column: `token_${most}` });
    expect(state.values.restricted).toHaveLength(most);
  });

  it("offers the others by name, and leaves a chosen one where it was ticked", async () => {
    const state = await found();
    state.columns.suggest();
    state.columns.open();
    expect(names(state.columns.others)).toEqual([
      "accounts.id",
      "accounts.email",
      "invoices.id",
      "invoices.account_id",
      "invoices.total",
    ]);
    state.columns.search = "ACCOUNTS.e";
    expect(names(state.columns.others)).toEqual(["accounts.email"]);
    state.columns.toggle({ table: "accounts", column: "email" });
    expect(names(state.columns.others)).toEqual(["accounts.email"]);
    expect(names(state.columns.listed)).not.toContain("accounts.email");
    state.columns.close();
    expect(names(state.columns.listed)).toContain("accounts.email");
  });

  it("lists only so many at once and says how many there are", async () => {
    const most = defaults.setup.columnsListedMax;
    const columns = Array.from({ length: most + 5 }, (_, i) => ({
      name: `c${i}`,
      looksSensitive: false,
    }));
    const state = await found([{ name: "wide", columns }]);
    state.columns.open();
    expect(state.columns.others).toHaveLength(most);
    expect(state.columns.matching).toBe(most + 5);
  });

  it("shows what a stored connection hides before any table was read", async () => {
    const { state } = await open({
      draft: existing({ restrictedColumns: [{ table: "Accounts", column: "EMAIL" }] }),
    });
    expect(state.tables).toBeNull();
    expect(names(state.columns.listed)).toEqual(["Accounts.EMAIL"]);
    await state.check();
    // Names are the same column however they are written, so it is listed once.
    expect(names(state.columns.listed)).toEqual([
      "Accounts.EMAIL",
      "accounts.password_hash",
      "accounts.recovery_code",
    ]);
    expect(state.values.restricted).toHaveLength(1);
    state.columns.toggle({ table: "accounts", column: "email" });
    expect(state.values.restricted).toEqual([]);
  });
});
