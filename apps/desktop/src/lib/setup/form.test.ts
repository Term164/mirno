import { describe, expect, it } from "vitest";
import { newDraft } from "../testing/setup-memory";
import {
  blankValues,
  fromDraft,
  isLowering,
  portAfterEngineChange,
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

  it("sends the schema only for PostgreSQL and drops blank restricted rows", () => {
    const values = server({ engine: "mysql", schema: "x" });
    values.restricted = [
      { key: 1, table: "", column: "" },
      { key: 2, table: " accounts ", column: "email" },
    ];
    const draft = toDraft(values);
    expect(draft.endpoint.kind === "mysql" && draft.endpoint.server.schema).toBeNull();
    expect(draft.restrictedColumns).toEqual([{ table: "accounts", column: "email" }]);
  });
});

describe("validation", () => {
  const rules = { projectRequired: true };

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
      /must be encrypted/,
    );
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
    expect(validateValues(values, limits, { projectRequired: true })["project"]).toBeDefined();
    expect(validateValues(values, limits, { projectRequired: false })["project"]).toBeUndefined();
  });

  it("needs a pair for each restricted column and a limit on how many", () => {
    const values = server();
    values.restricted = [
      { key: 1, table: "accounts", column: "" },
      { key: 2, table: "a", column: "b" },
      { key: 3, table: "c", column: "d" },
    ];
    const errors = validateValues(values, limits, rules);
    expect(errors["restricted.1.column"]).toBeDefined();
    expect(errors["restricted"]).toMatch(/at most 2/);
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
