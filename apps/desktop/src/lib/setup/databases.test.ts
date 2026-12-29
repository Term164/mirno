import { defaults, type CheckReport } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { passedReport } from "../testing/setup-memory";
import { SECRET, existing, focusAsked, open, sent } from "../testing/setup-harness";
import { addedText, checkSummary, checkTitle, namesText, sameServerText } from "./text";
import type { SetupState } from "./state.svelte";

/** What a check without a database answers. */
function listed(databases: string[], over: Partial<CheckReport> = {}): CheckReport {
  return passedReport({
    steps: [{ step: "database", status: "passed", message: "Choose the databases you want." }],
    server: null,
    identity: "notChecked",
    identityToken: null,
    agentAccess: { kind: "notChecked" },
    accountCreation: { kind: "notChecked" },
    tables: null,
    databases,
    ...over,
  });
}

function server(state: SetupState): void {
  state.values.host = "db.example.test";
  state.values.user = "reader";
  state.chooseSecretOption("password", "set");
  state.typeSecret("password", SECRET);
}

async function picking(names: string[], ...later: CheckReport[]) {
  const all = ["crm", "shop", "wiki"];
  const opened = await open({ reports: [listed(all), ...later, passedReport()] });
  server(opened.state);
  await opened.state.wizard.next();
  for (const name of names) opened.state.databases.toggle(name);
  return opened;
}

const database = (state: SetupState) => state.values.database;

describe("picking databases for a new connection", () => {
  it("lists them when no database is typed, and waits for a pick", async () => {
    const { state, transport } = await picking([]);
    expect(state.wizard.step).toBe("connect");
    expect(state.databases.offered).toBe(true);
    expect(state.databases.names).toEqual(["crm", "shop", "wiki"]);
    expect(focusAsked(state.wizard.focusPicker)).toBe(true);
    expect(sent(transport.requests, "checkDraft")[0]?.draft.name).toBe("db.example.test");
    await state.wizard.next();
    expect(state.wizard.step).toBe("connect");
    expect(state.databases.missing).toBe(true);
    expect(sent(transport.requests, "checkDraft")).toHaveLength(1);
  });

  it("goes on with one pick like with a typed database", async () => {
    const { state, transport } = await picking(["shop"]);
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(database(state)).toBe("shop");
    expect(state.values.name).toBe("shop");
    expect(state.databases.several).toBe(false);
    state.values.environment = "productionDump";
    await state.save();
    expect(sent(transport.requests, "saveDraft")).toHaveLength(1);
    expect(sent(transport.requests, "addDatabases")).toHaveLength(0);
  });

  it("does not ask when there is only one", async () => {
    const { state } = await open({ reports: [listed(["shop"]), passedReport()] });
    server(state);
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(database(state)).toBe("shop");
  });

  it("adds several at once, under the name of the server", async () => {
    const { state, transport } = await picking(["wiki", "crm"]);
    await state.wizard.next();
    expect(state.values.name).toBe("db.example.test");
    state.values.name = "Dumps";
    state.values.environment = "productionDump";
    await state.wizard.next();
    await state.wizard.next();
    const [request] = sent(transport.requests, "addDatabases");
    expect(request?.databases).toEqual(["crm", "wiki"]);
    expect(request?.source).toMatchObject({
      kind: "new",
      draft: { name: "Dumps", environment: "productionDump" },
      secrets: { password: { kind: "set", value: SECRET } },
    });
    expect(sent(transport.requests, "saveDraft")).toHaveLength(0);
    expect(state.added?.connections.map((c) => c.name)).toEqual(["crm", "wiki"]);
    expect(state.finished).toBe(true);
    expect(state.unsaved).toBe(false);
    expect(state.secrets.inputs.password.text).toBe("");
  });

  it("keeps everything when they cannot be added", async () => {
    const { state } = await open({
      reports: [listed(["crm", "shop"]), passedReport()],
      saveErrors: [{ code: "INVALID_REQUEST", message: "Too many." }],
    });
    server(state);
    await state.wizard.next();
    state.databases.toggleShown();
    await state.wizard.next();
    state.values.environment = "sandbox";
    await state.wizard.next();
    await state.wizard.next();
    expect(state.failed?.error.message).toBe("Too many.");
    expect(state.finished).toBe(false);
    expect(state.databases.picked).toEqual(["crm", "shop"]);
    expect(state.secrets.inputs.password.text).toBe(SECRET);
  });

  it("makes no accounts and lets no agent read without asking for several", async () => {
    const able = passedReport({
      agentAccess: { kind: "refused", reasons: ["This account can change data."] },
      accountCreation: { kind: "possible" },
    });
    const { state } = await picking(["crm", "shop"], able);
    state.values.agentReads = "withoutAsking";
    await state.wizard.next();
    state.chooseEnvironment("local");
    expect(state.values.agentReads).toBe("ask");
    expect(state.createsAccounts).toBe(false);
    state.databases.toggle("shop");
    expect(state.createsAccounts).toBe(true);
  });

  it("does not stop twice for the same warning about the way to the server", async () => {
    const warning = {
      step: "transport",
      status: "warning",
      message: "Not encrypted.",
    } as const;
    const base = listed(["crm", "shop"]);
    const { state } = await open({
      reports: [
        { ...base, steps: [warning, ...base.steps] },
        passedReport({ steps: [warning, ...passedReport().steps] }),
      ],
    });
    server(state);
    await state.wizard.next();
    state.databases.toggle("crm");
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
  });

  it("stops for a warning that is new", async () => {
    const unread = passedReport({
      steps: [{ step: "catalog", status: "warning", message: "Permission denied." }],
    });
    const { state } = await picking(["crm"], unread);
    await state.wizard.next();
    expect(state.wizard.step).toBe("connect");
    expect(state.wizard.holding).toBe(true);
  });

  it("forgets the picks for another server, and for a database that is typed instead", async () => {
    const { state } = await picking(["crm", "shop"]);
    await state.wizard.next();
    state.wizard.back();
    expect(state.databases.several).toBe(true);
    state.values.database = "archive";
    expect(state.databases.several).toBe(false);
    expect(state.databases.offered).toBe(false);
    state.values.database = "";
    state.values.host = "other.example.test";
    expect(state.databases.names).toBeNull();
    expect(state.databases.picked).toEqual([]);
  });

  it("moves on to the next pick when the first is taken back", async () => {
    const { state } = await picking(["crm", "shop"]);
    await state.wizard.next();
    state.wizard.back();
    state.databases.toggle("crm");
    expect(database(state)).toBe("shop");
    state.databases.toggle("shop");
    expect(database(state)).toBe("");
    expect(state.databases.offered).toBe(true);
  });

  it("chooses all that the search leaves", async () => {
    const { state } = await picking(["wiki"]);
    state.databases.search = "S";
    expect(state.databases.shown).toEqual(["shop"]);
    state.databases.toggleShown();
    expect(state.databases.picked).toEqual(["shop", "wiki"]);
    state.databases.toggleShown();
    expect(state.databases.picked).toEqual(["wiki"]);
  });

  it("asks for a name when it goes on without connecting", async () => {
    const failed = listed([], { outcome: "failed", databases: null });
    const { state } = await open({ reports: [failed] });
    server(state);
    await state.wizard.next();
    expect(state.wizard.skipOffered).toBe(true);
    state.wizard.skip();
    expect(state.wizard.step).toBe("connect");
    expect(state.fields.of("database")).toMatch(/name of the database/);
  });

  it("needs a database on MySQL", async () => {
    const { state, transport } = await open();
    server(state);
    state.setEngine("mysql");
    await state.wizard.next();
    expect(state.fields.of("database")).toMatch(/Enter/);
    expect(sent(transport.requests, "checkDraft")).toHaveLength(0);
  });
});

describe("other databases of a stored connection", () => {
  const stored = { draft: existing(), sameServer: ["crm"] };
  const report = passedReport({ databases: ["billing", "crm", "shop", "wiki"] });

  it("offers those that are not in Mirno yet, and adds them with the stored login", async () => {
    const { state, transport } = await open({ ...stored, reports: [report] });
    expect(state.databases.names).toBeNull();
    await state.check();
    expect(state.databases.names).toEqual(["shop", "wiki"]);
    state.databases.toggle("shop");
    expect(database(state)).toBe("billing");
    await state.addOthers();
    expect(sent(transport.requests, "addDatabases")).toEqual([
      {
        kind: "addDatabases",
        source: { kind: "existing", connectionId: "con_1" },
        databases: ["shop"],
        listed: ["billing", "crm", "shop", "wiki"],
      },
    ]);
    expect(state.databases.names).toEqual(["wiki"]);
    expect(state.unsaved).toBe(false);
  });

  it("waits until what was typed is saved", async () => {
    const { state, transport } = await open({ ...stored, reports: [report] });
    await state.check();
    state.databases.toggle("shop");
    state.values.name = "Other";
    expect(state.addBlocker).toMatch(/Save or undo/);
    await state.addOthers();
    expect(sent(transport.requests, "addDatabases")).toHaveLength(0);
  });

  it("says which others got a new password", async () => {
    const { state } = await open(stored);
    state.chooseSecretOption("password", "set");
    state.typeSecret("password", SECRET);
    await state.save();
    expect(state.saved?.sameServer).toEqual({ changed: ["crm"], failed: [] });
  });
});

describe("what is said about several databases", () => {
  it("counts them after a check that only listed them", () => {
    expect(checkSummary(listed(["a", "b"]))).toBe("Connected. This login can open 2 databases.");
    expect(checkTitle(listed(["a"]))).toBe("Connected");
  });

  it("names a few of many and counts the rest", () => {
    const most = defaults.setup.databasesNamedMax;
    const many = Array.from({ length: most + 3 }, (_, index) => `db${index}`);
    const text = namesText(many);
    expect(text).toContain(`db${most - 1}`);
    expect(text).not.toContain(`db${most}`);
    expect(text).toMatch(/ and 3 more$/);
    expect(namesText(many.slice(0, most))).not.toContain("more");
    // One more would take as much room as its name.
    expect(namesText(many.slice(0, most + 1))).not.toContain("more");
  });

  it("names what was changed or added and what was not", () => {
    expect(sameServerText({ changed: ["a", "b"], failed: ["c"] })).toBe(
      "a and b got the same address and login. c could not be changed and still has the old ones. Edit it to change that.",
    );
    const error = { code: "INTERNAL", message: "The disk is full." } as const;
    expect(addedText({ connections: [], failed: { database: "c", error } })).toContain(
      "c could not be added. The disk is full.",
    );
  });
});

describe("databases that appeared since", () => {
  it("stay marked when the list is read again, and are sent as seen", async () => {
    const all = ["billing", "crm", "shop"];
    const { state, transport } = await open({
      draft: existing(),
      reports: [
        passedReport({ databases: all, newDatabases: ["shop"] }),
        passedReport({ databases: all }),
      ],
    });
    await state.check();
    await state.check();
    expect(state.databases.isNew("shop")).toBe(true);
    expect(state.databases.isNew("crm")).toBe(false);
    state.databases.toggle("crm");
    await state.addOthers();
    expect(sent(transport.requests, "addDatabases")[0]?.listed).toEqual(all);
    expect(state.databases.isNew("shop")).toBe(true);
  });
});
