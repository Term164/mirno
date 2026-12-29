import { describe, expect, it } from "vitest";
import { newDraft } from "../testing/setup-memory";
import {
  blankValues,
  fromDraft,
  isLowering,
  opensReading,
  portAfterEngineChange,
  suggestedName,
  toDraft,
  type FormValues,
} from "./form";
import {
  eachSecret,
  noSecretInput,
  secretChanges,
  type EachSecret,
  type SecretInput,
} from "./secret-input";
import { isLoopbackHost, fieldInUse, validateValues } from "./validate";
import { defaults } from "@mirno/contracts";

const limits = {
  nameMaxChars: 20,
  projectNameMaxChars: 20,
  hostMaxChars: 253,
  identifierMaxChars: 128,
  userMaxChars: 128,
  pathMaxChars: 1024,
  entryMaxChars: 10,
  restrictedColumnsMax: 2,
};

function server(over: Partial<FormValues> = {}): FormValues {
  return {
    ...blankValues(),
    projectId: "prj_mine",
    name: "Billing",
    host: "db.example.test",
    database: "billing",
    user: "reader",
    ...over,
  };
}

describe("new copies of a database", () => {
  it("are used only for PostgreSQL and outside production", () => {
    const sent = (over: Partial<FormValues>) =>
      toDraft(server({ followsReplaced: true, ...over })).followsReplaced;
    expect(sent({ environment: "productionDump" })).toBe(true);
    expect(sent({ environment: "local" })).toBe(true);
    expect(sent({ environment: "production" })).toBe(false);
    expect(sent({ environment: "unclassified" })).toBe(false);
    expect(sent({ environment: "sandbox", engine: "mysql" })).toBe(false);
  });
});

describe("default ports", () => {
  it("come from config/defaults.json and follow the engine until the person types one", () => {
    expect(blankValues().port).toBe(String(defaults.setup.defaultPorts.postgres));
    expect(portAfterEngineChange("5432", "mysql")).toBe(String(defaults.setup.defaultPorts.mysql));
    expect(portAfterEngineChange("6000", "mysql")).toBe("6000");
    expect(portAfterEngineChange("3306", "sqlite")).toBe("");
  });
});

describe("drafts", () => {
  it("round trips a loaded draft", () => {
    const draft = newDraft("prj_mine");
    draft.name = "Billing";
    expect(toDraft(fromDraft(draft))).toEqual(draft);
  });

  it("sends the account for changes, and none for an empty field", () => {
    const sent = (over: Partial<FormValues>) => {
      const { endpoint } = toDraft(server({ changeUser: " writer ", ...over }));
      if (endpoint.kind === "sqlite") throw new Error("unexpected");
      return endpoint.server.changeUser;
    };
    expect(sent({})).toBe("writer");
    expect(sent({ changeUser: " " })).toBeNull();
    expect(sent({ engine: "mysql" })).toBe("writer");
  });

  it("sends the chosen encryption and reads it back", () => {
    for (const tls of ["verify", "loopbackOnly", "unencrypted"] as const) {
      const draft = toDraft(server({ tls }));
      expect(draft.endpoint.kind !== "sqlite" && draft.endpoint.server.tls.kind).toBe(tls);
      expect(fromDraft(draft).tls).toBe(tls);
    }
  });

  it("sends the schema only for PostgreSQL", () => {
    const draft = toDraft(server({ engine: "mysql", schema: "x" }));
    expect(draft.endpoint.kind === "mysql" && draft.endpoint.server.schema).toBeNull();
  });

  it("names a connection after its file or its database, as long as a name may be", () => {
    const named = (over: Partial<FormValues>) => suggestedName(server(over), limits);
    expect(named({ engine: "sqlite", sqlitePath: "/data/shop.v2.sqlite" })).toBe("shop.v2");
    expect(named({ engine: "sqlite", sqlitePath: "C:\\data\\shop.db" })).toBe("shop");
    expect(named({ database: " billing " })).toBe("billing");
    expect(named({ database: "x".repeat(30) })).toBe("x".repeat(20));
    // One that is not chosen yet is named after its server.
    expect(named({ database: "" })).toBe("db.example.test");
  });
});

describe("validation", () => {
  const rules = { projectRequired: true, environmentRequired: false };

  it("uses the service's limits and names the field", () => {
    const errors = validateValues(server({ name: "x".repeat(21), port: "70000" }), limits, rules);
    expect(errors["name"]).toMatch(/at most 20/);
    expect(errors["port"]).toMatch(/1 to 65535/);
  });

  it("refuses system databases, unencrypted remote servers and loose paths", () => {
    expect(validateValues(server({ database: "mysql" }), limits, rules)["database"]).toMatch(
      /system database/,
    );
    expect(validateValues(server({ tls: "loopbackOnly" }), limits, rules)["tls"]).toMatch(
      /on another machine/,
    );
    expect(validateValues(server({ tls: "unencrypted" }), limits, rules)["tls"]).toBeUndefined();
    expect(
      validateValues(server({ engine: "sqlite", sqlitePath: "data/x.db" }), limits, rules)[
        "sqlitePath"
      ],
    ).toMatch(/full path/);
  });

  it("wants another account for changes than the one that reads", () => {
    const problem = (changeUser: string) =>
      validateValues(server({ changeUser }), limits, rules)["changeUser"];
    expect(problem("")).toBeUndefined();
    expect(problem("writer")).toBeUndefined();
    expect(problem(" reader ")).toMatch(/another account/);
  });

  it("needs a project for a new connection only", () => {
    const values = server({ projectId: null });
    expect(validateValues(values, limits, rules)["project"]).toBeDefined();
    expect(
      validateValues(values, limits, { ...rules, projectRequired: false })["project"],
    ).toBeUndefined();
  });

  it("has a limit on how many columns are hidden", () => {
    const values = server();
    values.restricted = ["a", "b", "c"].map((column) => ({ table: "accounts", column }));
    expect(validateValues(values, limits, rules)["restricted"]).toMatch(/at most 2/);
  });

  it("needs an answer to what a new database is, and lets an older connection stay open", () => {
    const problem = (environment: FormValues["environment"], environmentRequired: boolean) =>
      validateValues(server({ environment }), limits, { ...rules, environmentRequired })[
        "environment"
      ];
    expect(problem("unclassified", true)).toMatch(/Choose/);
    expect(problem("production", true)).toBeUndefined();
    expect(problem("unclassified", false)).toBeUndefined();
  });

  it("knows loopback hosts the way the service does", () => {
    expect(isLoopbackHost("localhost")).toBe(true);
    expect(isLoopbackHost("[::1]")).toBe(true);
    expect(isLoopbackHost("127.0.0.1")).toBe(true);
    expect(isLoopbackHost("127.0.0.999")).toBe(false);
    expect(isLoopbackHost("db.localhost.example")).toBe(false);
  });
});

describe("secrets", () => {
  const stored = eachSecret(() => "stored" as const);
  const typed = (over: Partial<EachSecret<SecretInput>> = {}) => ({
    ...eachSecret(noSecretInput),
    ...over,
  });

  it("turns the three choices into the three changes", () => {
    const choices = [
      [
        { change: "set", text: "typed" },
        { kind: "set", value: "typed" },
      ],
      [{ change: "clear", text: "" }, { kind: "clear" }],
      [{ change: "keep", text: "" }, { kind: "keep" }],
    ] as const;
    for (const [password, change] of choices) {
      expect(secretChanges(server(), typed({ password }), stored).password).toEqual(change);
    }
  });

  it("clears a secret the connection no longer takes, and keeps nothing for SQLite", () => {
    const sqlite = server({ engine: "sqlite" });
    const inputs = typed({ password: { change: "set", text: "x" } });
    expect(secretChanges(sqlite, inputs, stored)).toEqual(eachSecret(() => ({ kind: "clear" })));
    const none = secretChanges(
      sqlite,
      typed(),
      eachSecret(() => "notSet"),
    );
    expect(none).toEqual(eachSecret(() => ({ kind: "keep" })));
  });

  it("takes a password for changes only with an account that makes them", () => {
    const inputs = typed({ changePassword: { change: "set", text: "typed" } });
    const set = { kind: "set", value: "typed" };
    const change = (over: Partial<FormValues>) =>
      secretChanges(server(over), inputs, stored).changePassword;
    expect(change({ changeUser: "writer" })).toEqual(set);
    expect(change({ changeUser: "  " })).toEqual({ kind: "clear" });
    expect(change({ changeUser: "writer", engine: "mysql" })).toEqual(set);
    expect(change({ changeUser: "writer", engine: "sqlite" })).toEqual({ kind: "clear" });
  });

  it("counts only the fields the form still shows", () => {
    const base = server({});
    expect(fieldInUse(base, "sqlitePath")).toBe(false);
    expect(fieldInUse({ ...base, engine: "sqlite" }, "sqlitePath")).toBe(true);
    expect(fieldInUse({ ...base, engine: "sqlite" }, "password")).toBe(false);
    expect(fieldInUse(base, "caFile")).toBe(true);
    expect(fieldInUse({ ...base, tls: "loopbackOnly" }, "caFile")).toBe(false);
    const keyed = { ...base, ssh: true, sshAuth: "keyFile" as const };
    expect(fieldInUse(keyed, "sshKeyPath")).toBe(true);
    expect(fieldInUse(keyed, "sshPassphrase")).toBe(true);
    expect(fieldInUse({ ...keyed, sshAuth: "agent" }, "sshKeyPath")).toBe(false);
    expect(fieldInUse({ ...keyed, ssh: false }, "sshPassphrase")).toBe(false);
    expect(fieldInUse(base, "name")).toBe(true);
  });
});

describe("lowering", () => {
  it("is moving from a strict environment to a less strict one", () => {
    expect(isLowering("production", "local")).toBe(true);
    expect(isLowering("unclassified", "sandbox")).toBe(true);
    expect(isLowering("local", "production")).toBe(false);
    expect(isLowering("production", "unclassified")).toBe(false);
  });
});

describe("a save that lets agents read without asking", () => {
  const before = server({
    host: "db.example.test",
    environment: "local",
    agentReads: "withoutAsking",
    restricted: [{ table: "accounts", column: "Email" }],
  });

  it("needs a yes when it is new, for another database, or for a column that was hidden", () => {
    expect(opensReading(null, before)).toBe(true);
    expect(opensReading({ ...before, agentReads: "ask" }, before)).toBe(true);
    expect(opensReading(before, { ...before, database: "other" })).toBe(true);
    expect(opensReading(before, { ...before, restricted: [] })).toBe(true);
    expect(opensReading(before, { ...before, tls: "unencrypted" })).toBe(true);
    expect(opensReading(before, { ...before, followsReplaced: true })).toBe(true);
  });

  it("needs none when agents can read no more than before", () => {
    const same = { ...before, name: "Another name" };
    same.restricted = [
      { table: "Accounts", column: "email" },
      { table: "accounts", column: "id" },
    ];
    expect(opensReading(before, same)).toBe(false);
    expect(opensReading(before, { ...before, agentReads: "never" })).toBe(false);
    // The service asks about neither of these.
    expect(opensReading(before, { ...before, user: "other" })).toBe(false);
    expect(opensReading(before, { ...before, caFile: "/ca.pem" })).toBe(false);
    const open = { ...before, tls: "unencrypted" as const };
    expect(opensReading(open, { ...open, name: "Another name" })).toBe(false);
  });

  it("needs none for a database on this computer", () => {
    expect(opensReading(null, { ...before, host: "127.0.0.1" })).toBe(false);
    expect(opensReading(null, { ...before, engine: "sqlite", sqlitePath: "/a.db" })).toBe(false);
    // Behind a tunnel the address says nothing about where the database is.
    expect(opensReading(null, { ...before, host: "localhost", ssh: true })).toBe(true);
  });
});
