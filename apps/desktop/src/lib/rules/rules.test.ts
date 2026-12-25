import type { Grant, Provider } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import {
  actorLabel,
  describeGrant,
  hideableColumns,
  isGrantActive,
  splitGrants,
  tablesText,
} from "./grants";
import { providers } from "../testing/lumen";
import { secondsUntil } from "./preview";
import {
  answererLabel,
  effortName,
  nextStep,
  providerObstacle,
  providerStatusText,
  shortList,
} from "./provider";

const NOW = Date.parse("2026-12-22T10:00:00Z");
const grant = (id: string, expiresAt: string, revokedAt: string | null = null): Grant =>
  ({ id, expiresAt, revokedAt }) as Grant;

describe("grants", () => {
  it("are active until revoked or expired", () => {
    expect(isGrantActive(grant("a", "2026-12-22T11:00:00Z"), NOW)).toBe(true);
    expect(isGrantActive(grant("b", "2026-12-22T09:00:00Z"), NOW)).toBe(false);
    expect(isGrantActive(grant("c", "2026-12-22T10:00:00Z"), NOW)).toBe(false);
    expect(isGrantActive(grant("d", "2026-12-22T11:00:00Z", "2026-12-22T09:30:00Z"), NOW)).toBe(
      false,
    );
  });

  it("split into active and past without losing order", () => {
    const list = [
      grant("a", "2026-12-22T11:00:00Z"),
      grant("b", "2026-12-22T09:00:00Z"),
      grant("c", "2026-12-23T11:00:00Z"),
    ];
    const { active, past } = splitGrants(list, NOW);
    expect(active.map((g) => g.id)).toEqual(["a", "c"]);
    expect(past.map((g) => g.id)).toEqual(["b"]);
  });
});

describe("preview countdown", () => {
  it("counts whole seconds and stops at zero", () => {
    expect(secondsUntil("2026-12-22T10:01:30.900Z", NOW)).toBe(90);
    expect(secondsUntil("2026-12-22T09:59:00Z", NOW)).toBe(0);
  });
});

describe("who answers", () => {
  const provider = providers()[0]!;
  const model = provider.models[0]!;

  it("is named by the model and how hard it thinks", () => {
    expect(answererLabel(provider, model, "high")).toBe("Standard · High");
    expect(answererLabel(provider, model, null)).toBe("Standard");
  });

  it("is named by the program while there is no model to name", () => {
    expect(answererLabel(provider, null, null)).toBe("Codex");
    const out = { ...provider, status: { kind: "notAuthenticated", version: "1" } } as Provider;
    expect(answererLabel(out, model, "high")).toBe("Codex");
    expect(answererLabel(null, null, null)).toBe("No provider");
  });

  it("has a word for each level, also for one that Mirno does not know", () => {
    expect(effortName("xhigh")).toBe("Extra high");
    expect(effortName("ultra")).toBe("Ultra");
    expect(effortName("constructor")).toBe("Constructor");
  });
});

describe("the short list of models", () => {
  const models = ["a", "b", "c", "d", "e"].map((id) => ({
    id,
    name: id,
    description: null,
    efforts: [],
  }));
  const short = (used: string[], max = 3) => shortList(models, used, max).map(({ id }) => id);

  it("starts with what the program puts first", () => {
    expect(short([])).toEqual(["a", "b", "c"]);
    expect(short([], 9)).toEqual(["a", "b", "c", "d", "e"]);
  });

  it("has room for what was used last, and keeps the order of the program", () => {
    expect(short(["e"])).toEqual(["a", "b", "e"]);
    expect(short(["e", "gone", "b", "d", "a"])).toEqual(["b", "d", "e"]);
    expect(short(["a", "a"])).toEqual(["a", "b", "c"]);
  });
});

describe("provider status text", () => {
  it("says something plain for every state", () => {
    const kinds = [
      "checking",
      "ready",
      "notInstalled",
      "notAuthenticated",
      "unsupportedVersion",
      "unavailable",
    ];
    const texts = kinds.map((kind) => providerStatusText({ kind } as Provider["status"]));
    expect(new Set(texts).size).toBe(kinds.length);
    expect(providerStatusText(undefined)).toBe("No provider");
  });

  it("names what is in the way, and nothing when nothing is", () => {
    const provider = providers()[0]!;
    const step = (status: Provider["status"], over: Partial<Provider> = {}) =>
      nextStep({ ...provider, ...over, status });
    expect(step({ kind: "ready", version: "1" })).toBeNull();
    expect(step({ kind: "notInstalled" })?.command).toBe(provider.setup!.install);
    expect(step({ kind: "notAuthenticated", version: "1" })?.command).toBe(provider.setup!.signIn);
    // Where no agent can work there is no command, only the reason.
    expect(step({ kind: "notInstalled" }, { setup: null })?.command).toBeNull();
    expect(step({ kind: "unavailable", reason: "Because." })?.text).toBe("Because.");
    expect(providerObstacle({ kind: "checking" })).toBeNull();
    expect(providerObstacle({ kind: "ready", version: "1" })).toBeNull();
    expect(providerObstacle({ kind: "notInstalled" })).toMatch(/Install/);
    expect(providerObstacle({ kind: "notAuthenticated", version: "1" })).toMatch(/Sign in/);
    expect(providerObstacle({ kind: "unavailable", reason: "Because." })).toBe("Because.");
  });
});

describe("describing a grant", () => {
  const table = (schema: string, name: string, columns: string[]) => ({
    schema,
    name,
    columns: columns.map((column) => ({ name: column })),
  });

  it("names the actor the same way everywhere", () => {
    expect(actorLabel({ kind: "person" })).toBe("you");
    expect(actorLabel({ kind: "agent", providerId: "p", threadId: "t" } as never)).toBe("an agent");
    expect(actorLabel({ kind: "externalClient", name: "T3 Code" } as never)).toBe("T3 Code");
    const agent = { kind: "agent", providerId: "p", threadId: "t" } as never;
    expect(actorLabel(agent, (id) => (id === "p" ? "Claude Code" : undefined))).toBe("Claude Code");
    expect(actorLabel(agent, () => undefined)).toBe("an agent");
  });

  it("says every table when none are named", () => {
    expect(tablesText([])).toBe("Every table the restricted reader can see");
    expect(tablesText([{ schema: "main", name: "orders" }])).toBe("main.orders");
  });

  it("lists actions and hidden columns, or null when nothing is hidden", () => {
    const shown = describeGrant({
      actor: { kind: "person" },
      tables: [],
      actions: ["runQuery", "readMetadata"],
      deniedColumns: [],
    } as never);
    expect(shown).toMatchObject({
      actions: "Run read-only queries · Read table and column definitions",
      hidden: null,
    });
    expect(
      describeGrant({
        actor: { kind: "person" },
        tables: [],
        actions: [],
        deniedColumns: ["email", "phone"],
      } as never).hidden,
    ).toBe("email, phone");
  });

  it("sets apart a column the reader account cannot read in any table", () => {
    const column = (name: string, restricted: boolean) => ({ name, restricted });
    const catalog = {
      tables: [
        { schema: "main", name: "a", columns: [column("code", true), column("email", true)] },
        { schema: "main", name: "b", columns: [column("email", false)] },
      ],
    } as never;
    expect(hideableColumns(catalog, [])).toEqual([
      { name: "code", tables: ["a"], restricted: true },
      { name: "email", tables: ["a", "b"], restricted: false },
    ]);
  });

  it("offers a column name once with every table that has it", () => {
    const catalog = {
      tables: [
        table("main", "a", ["id", "email"]),
        table("main", "b", ["email"]),
        table("x", "c", ["zip"]),
      ],
    } as never;
    expect(hideableColumns(catalog, [])).toEqual([
      { name: "id", tables: ["a"], restricted: false },
      { name: "email", tables: ["a", "b"], restricted: false },
      { name: "zip", tables: ["c"], restricted: false },
    ]);
    expect(hideableColumns(catalog, [{ schema: "main", name: "b" }])).toEqual([
      { name: "email", tables: ["b"], restricted: false },
    ]);
    expect(hideableColumns(null, [])).toEqual([]);
  });
});
