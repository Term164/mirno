import { MirnoError, requestOf } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { PendingRequests } from "./pending";

describe("PendingRequests", () => {
  it("gives an answer to the request that waits for it", async () => {
    const pending = new PendingRequests<string>();
    const first = pending.add("a");
    const second = pending.add("b");
    pending.resolve("b", "two");
    pending.resolve("a", "one");
    expect(await first).toBe("one");
    expect(await second).toBe("two");
  });

  it("drops an answer nobody waits for, and a repeated one", async () => {
    const pending = new PendingRequests<string>();
    pending.resolve("unknown", "x");
    const waiting = pending.add("a");
    pending.resolve("a", "first");
    pending.resolve("a", "second");
    expect(await waiting).toBe("first");
  });

  it("ends every waiting request on failAll and nothing after", async () => {
    const pending = new PendingRequests<string>();
    const waiting = [pending.add("a"), pending.add("b")];
    pending.failAll("lost");
    expect(await Promise.all(waiting)).toEqual(["lost", "lost"]);
    pending.failAll("again");
  });
});

describe("requestOf", () => {
  const ask = { kind: "bootstrap" } as const;

  it("returns the response of the same kind", async () => {
    const response = { kind: "bootstrap" } as const;
    await expect(requestOf(async () => ({ kind: "ok", response }), ask)).resolves.toBe(response);
  });

  it("throws the service's error", async () => {
    const error = { code: "BUSY", message: "Busy." } as const;
    await expect(requestOf(async () => ({ kind: "error", error }), ask)).rejects.toMatchObject({
      detail: error,
    });
  });

  it("refuses an answer of another kind", async () => {
    const send = async () => ({ kind: "ok" as const, response: { kind: "disconnect" } });
    const failure = await requestOf(send, ask).catch((e: unknown) => e);
    expect(failure).toBeInstanceOf(MirnoError);
    expect((failure as MirnoError).detail.code).toBe("INTERNAL");
  });
});
