import type { Connection } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { lumenConnections } from "../testing/lumen";
import { runBlockReason, type RunTarget } from "./run";

const ready = (): Connection => lumenConnections()[0]!;
const target = (change: Partial<RunTarget> = {}): RunTarget => ({
  connection: ready(),
  removed: null,
  linkUp: true,
  ...change,
});
const withStatus = (status: Connection["status"]): Connection => ({ ...ready(), status });

describe("runBlockReason", () => {
  it("is null when the query can run", () => {
    expect(runBlockReason(target())).toBeNull();
  });

  it("names a removed connection and what to do", () => {
    const reason = runBlockReason(
      target({ connection: null, removed: { name: "Staging", dialect: "sqlite" } }),
    );
    expect(reason).toBe("Staging was removed. Copy the query to another connection to run it.");
  });

  it("says when the project no longer has the connection", () => {
    expect(runBlockReason(target({ connection: null }))).toMatch(/no longer in the project/);
  });

  it("names the connection while it is down, connecting or failed", () => {
    const name = ready().name;
    expect(runBlockReason(target({ connection: withStatus({ kind: "disconnected" }) }))).toBe(
      `${name} is disconnected.`,
    );
    expect(runBlockReason(target({ connection: withStatus({ kind: "connecting" }) }))).toBe(
      `${name} is connecting.`,
    );
    const failed = withStatus({
      kind: "failed",
      error: { code: "DISCONNECTED", message: "The host did not answer." },
    });
    expect(runBlockReason(target({ connection: failed }))).toBe(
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
    expect(runBlockReason(target({ connection }))).toBe("Reads cannot be limited on this server.");
  });

  it("says when the service cannot be reached", () => {
    expect(runBlockReason(target({ linkUp: false }))).toBe("The service is not reachable.");
  });
});
