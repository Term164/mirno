import { describe, expect, it } from "vitest";
import { readConnectionUrl, type UrlParts } from "./url";

function parts(text: string): UrlParts {
  const read = readConnectionUrl(text);
  if (read?.kind !== "parts") throw new Error(`not read: ${read?.message ?? "no URL"}`);
  return read.parts;
}

describe("readConnectionUrl", () => {
  it("reads what hosting services hand out", () => {
    const { values, password } = parts(
      "postgresql://reader:p%40ss@ep-one.eu.example.test/shop?sslmode=require&channel_binding=require",
    );
    expect(values).toMatchObject({
      engine: "postgres",
      host: "ep-one.eu.example.test",
      port: "5432",
      database: "shop",
      user: "reader",
      tls: "verify",
    });
    expect(password).toBe("p@ss");
    expect(parts("postgres://reader:p@ss@db.example.test/shop")).toMatchObject({
      values: { host: "db.example.test" },
      password: "p@ss",
    });
  });

  it("takes the port, MySQL, a schema and an address in brackets", () => {
    expect(parts("mysql://root@db.example.test:3307/shop").values).toMatchObject({
      engine: "mysql",
      port: "3307",
      schema: "",
    });
    expect(parts("mysql://db.example.test/shop").values.port).toBe("3306");
    expect(parts("postgres://a@db.example.test:80/shop").values.port).toBe("80");
    expect(parts("postgres://a@[::1]:5433/shop?schema=core").values).toMatchObject({
      host: "::1",
      port: "5433",
      schema: "core",
    });
    expect(parts("postgres://a@h.test/shop?options=-c%20search_path%3Dcore").values.schema).toBe(
      "core",
    );
    expect(parts("jdbc:postgresql://db.example.test/shop?user=reader&password=x").values.user).toBe(
      "reader",
    );
  });

  it("does not turn off encryption for a server elsewhere", () => {
    expect(parts("postgres://a@db.example.test/shop?sslmode=disable").values.tls).toBe("verify");
    expect(parts("postgres://a@localhost/shop?sslmode=disable").values.tls).toBe("loopbackOnly");
    expect(parts("postgres://a@localhost/shop").values.tls).toBe("verify");
  });

  it("does not take the database for a host that is left out", () => {
    for (const text of [
      "postgres:///shop",
      "postgres://",
      "mysql://?user=reader",
      "postgres://reader:secret@/shop",
      "postgres://reader:secret@:5432/shop",
    ]) {
      const read = readConnectionUrl(text);
      expect(read, text).toMatchObject({ kind: "unreadable" });
      expect(JSON.stringify(read)).toMatch(/no host/);
      expect(JSON.stringify(read)).not.toMatch(/secret/);
    }
  });

  it("leaves a plain host alone", () => {
    for (const text of ["", "db.example.test", "db.example.test:5432", "10.0.0.1"])
      expect(readConnectionUrl(text)).toBeNull();
  });

  it("does not guess, and does not repeat what it could not read", () => {
    for (const text of [
      "postgres://reader:se#cret@db.example.test/shop",
      "postgres://reader:12/secret@db.example.test/shop",
      "postgres://reader:p@secret/x@db.example.test/shop",
      "postgres://reader:p@secret?x@db.example.test/shop",
      "postgres://reader:p@secret#x@db.example.test/shop",
      "postgres://reader:12\\secret@db.example.test/shop",
      "postgres://reader:p@secret\\x@db.example.test/shop",
      "postgres://reader:secret@db.example.test:port/shop",
      "postgres://reader:%ZZsecret@db.example.test/shop",
      "mongodb://reader:secret@db.example.test/shop",
    ]) {
      const read = readConnectionUrl(text);
      expect(read?.kind).toBe("unreadable");
      expect(JSON.stringify(read)).not.toMatch(/secret|cret@/);
    }
  });
});
