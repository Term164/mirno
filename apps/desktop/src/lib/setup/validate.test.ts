import { describe, expect, it } from "vitest";
import { limitsFromDefaults, type Dialect } from "@mirno/contracts";
import hidden from "../../../../../tests/shared/hidden-characters.json";
import rules from "../../../../../tests/shared/input-rules.json";
import { blankValues, type FormValues } from "./form";
import { fieldInUse, isLoopbackHost, validateValues } from "./validate";

/** A form that passes, with every part of it in use. */
function filled(engine: Dialect): FormValues {
  return {
    ...blankValues(),
    projectId: "prj_mine",
    name: "Billing",
    engine,
    host: "db.example.test",
    database: "shop",
    user: "reader",
    ssh: true,
    sshHost: "jump.example.test",
    sshPort: "22",
    sshUser: "me",
    sshAuth: "keyFile",
    sshKeyPath: "/keys/id",
    sqlitePath: "/data/shop.db",
  };
}

const problems = (values: FormValues) =>
  validateValues(values, limitsFromDefaults(), {
    projectRequired: true,
    environmentRequired: false,
  });

// `crates/core/src/setup/validate.rs` reads the same files, so the window and the service agree.
describe("the rules shared with the service", () => {
  it("judges every field alike", () => {
    for (const { field, value, accepted, engine } of rules.fields as {
      field: keyof FormValues;
      value: string;
      accepted: boolean;
      engine?: Dialect;
    }[]) {
      const values = filled(engine ?? (field === "sqlitePath" ? "sqlite" : "postgres"));
      const found = Object.keys(problems({ ...values, [field]: value }));
      expect(found, `${field} ${JSON.stringify(value)}`).toEqual(accepted ? [] : [field]);
    }
  });

  it("takes the same characters for hidden ones", () => {
    const listed = (code: number) => hidden.some(([from, to]) => code >= from! && code <= to!);
    for (let code = 0; code <= 0x10ffff; code += 1) {
      if (code >= 0xd800 && code <= 0xdfff) continue;
      const text = `a${String.fromCodePoint(code)}b`;
      const refused = "name" in problems({ ...filled("sqlite"), name: text });
      if (refused !== listed(code)) expect.fail(`U+${code.toString(16)} ${refused}`);
    }
  });

  it("knows the same hosts as this computer", () => {
    for (const host of rules.loopback) expect(isLoopbackHost(host), host).toBe(true);
    for (const host of rules.elsewhere) expect(isLoopbackHost(host), host).toBe(false);
  });
});

describe("a field that is in use", () => {
  it("belongs to the engine and the route in the form", () => {
    const server = ["host", "port", "database", "user", "changeUser", "tls"];
    const ssh = ["sshHost", "sshPort", "sshUser"];
    const inUse = (values: FormValues, fields: string[]) =>
      fields.filter((field) => fieldInUse(values, field));
    expect(inUse(filled("sqlite"), [...server, ...ssh, "schema"])).toEqual([]);
    expect(inUse(filled("mysql"), [...server, ...ssh, "schema"])).toEqual([...server, ...ssh]);
    expect(inUse(filled("postgres"), ["schema"])).toEqual(["schema"]);
    expect(inUse({ ...filled("postgres"), ssh: false }, ssh)).toEqual([]);
  });
});
