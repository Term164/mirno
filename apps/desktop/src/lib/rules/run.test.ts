import type { Connection } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { lumenConnections } from "../testing/lumen";
import { runBlock, type RunTarget } from "./run";

const ready = (): Connection => lumenConnections()[0]!;
const target = (change: Partial<RunTarget> = {}): RunTarget => ({
  connection: ready(),
  removed: null,
  linkUp: true,
  ...change,
});
const reason = (t: RunTarget): string | null => runBlock(t)?.message ?? null;
const withStatus = (status: Connection["status"]): Connection => ({ ...ready(), status });

describe("runBlock", () => {
  it("is null when the query can run", () => {
    expect(reason(target())).toBeNull();
  });

  it("names a removed connection and what to do", () => {
    const text = reason(
      target({ connection: null, removed: { name: "Staging", dialect: "sqlite" } }),
    );
    expect(text).toBe("Staging was removed. Copy the query to another connection to run it.");
  });

  it("says when the project no longer has the connection", () => {
    expect(reason(target({ connection: null }))).toMatch(/no longer in the project/);
  });

  it("names the connection while it is down, connecting or failed", () => {
    const name = ready().name;
    expect(reason(target({ connection: withStatus({ kind: "disconnected" }) }))).toBe(
      `${name} is disconnected.`,
    );
    expect(reason(target({ connection: withStatus({ kind: "connecting" }) }))).toBe(
      `${name} is connecting.`,
    );
    const failed = withStatus({
      kind: "failed",
      error: { code: "DISCONNECTED", message: "The host did not answer." },
    });
    expect(reason(target({ connection: failed }))).toBe(
      `${name} could not connect. The host did not answer.`,
    );
  });

  it("gives the reason a capability is off", () => {
    const connection: Connection = {
      ...ready(),
      capabilities: {
        ...ready().capabilities,
        safeReads: { kind: "disabled", reason: "Reads cannot be limited on this server." },
      },
    };
    expect(reason(target({ connection }))).toBe("Reads cannot be limited on this server.");
  });

  it("says when the service cannot be reached", () => {
    expect(reason(target({ linkUp: false }))).toBe("The service is not reachable.");
  });

  it("checks the link first, so a down service is not blamed on the connection", () => {
    const block = runBlock(
      target({ linkUp: false, connection: withStatus({ kind: "disconnected" }) }),
    );
    expect(block).toEqual({ message: "The service is not reachable.", code: "DISCONNECTED" });
  });

  it("offers Reconnect only when connecting again helps", () => {
    const down = runBlock(target({ connection: withStatus({ kind: "disconnected" }) }));
    expect(down).toMatchObject({ code: "DISCONNECTED", nextAction: "reconnect" });
    const failed = runBlock(
      target({
        connection: withStatus({
          kind: "failed",
          error: { code: "DISCONNECTED", message: "The host did not answer." },
        }),
      }),
    );
    expect(failed).toMatchObject({ code: "CONNECTION_FAILED", nextAction: "reconnect" });
  });

  it("gives a disabled capability and a removed connection their own code and no button", () => {
    const connection: Connection = {
      ...ready(),
      capabilities: {
        ...ready().capabilities,
        safeReads: { kind: "disabled", reason: "Reads cannot be limited on this server." },
      },
    };
    const off = runBlock(target({ connection }));
    expect(off).toEqual({
      message: "Reads cannot be limited on this server.",
      code: "CAPABILITY_DISABLED",
    });
    const gone = runBlock(
      target({ connection: null, removed: { name: "Staging", dialect: "sqlite" } }),
    );
    expect(gone?.code).toBe("NOT_FOUND");
    expect(gone?.nextAction).toBeUndefined();
  });
});
