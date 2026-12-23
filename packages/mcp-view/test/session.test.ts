import { describe, expect, it } from "vitest";
import type { loadResult, ViewResult } from "../src/load";
import { ViewSession, type HostPort } from "../src/session.svelte";
import { failed } from "./fixtures";

const ticketAnswer = (ticket: string) => ({
  content: [{ type: "text", text: "Shown." }],
  _meta: { "mirno/ticket": ticket },
});
const host = (canCallTools = true): HostPort => ({
  canCallTools,
  callTool: async () => ({ content: [] }),
});
const result = (title: string) => ({ title }) as unknown as ViewResult;

/** A loader the test finishes by hand, in any order. */
function loaders() {
  const waiting = new Map<string, (value: Awaited<ReturnType<typeof loadResult>>) => void>();
  const load = ((ticket: string) =>
    new Promise((resolve) => waiting.set(ticket, resolve))) as unknown as typeof loadResult;
  return {
    load,
    finish: (ticket: string, title: string) =>
      waiting.get(ticket)?.({ kind: "result", result: result(title) }),
  };
}

describe("ViewSession", () => {
  it("waits, then loads, then shows the result", async () => {
    const { load, finish } = loaders();
    const session = new ViewSession(load);
    expect(session.phase.kind).toBe("waiting");
    const done = session.answer(host(), ticketAnswer("t1"));
    expect(session.phase.kind).toBe("loading");
    finish("t1", "First");
    await done;
    expect(session.phase).toMatchObject({ kind: "result", result: { title: "First" } });
  });

  it("leaves out the rows of an earlier answer that arrive after a newer one", async () => {
    const { load, finish } = loaders();
    const session = new ViewSession(load);
    const first = session.answer(host(), ticketAnswer("old"));
    const second = session.answer(host(), ticketAnswer("new"));
    finish("new", "New");
    await second;
    finish("old", "Old");
    await first;
    expect(session.phase).toMatchObject({ kind: "result", result: { title: "New" } });
  });

  it("does not let a late answer replace a view that was cancelled or closed", async () => {
    const { load, finish } = loaders();
    const session = new ViewSession(load);
    const pending = session.answer(host(), ticketAnswer("t"));
    session.show({ kind: "cancelled" });
    finish("t", "Late");
    await pending;
    expect(session.phase.kind).toBe("cancelled");
    session.show({ kind: "closed" });
    expect(session.phase.kind).toBe("closed");
  });

  it("says unreachable when the host does not pass calls on, or the read fails", async () => {
    const session = new ViewSession((() => Promise.reject(new Error("gone"))) as typeof loadResult);
    await session.answer(host(false), ticketAnswer("t"));
    expect(session.phase).toEqual({ kind: "unreachable", reason: null });
    await session.answer(host(), ticketAnswer("t"));
    expect(session.phase).toEqual({ kind: "unreachable", reason: "gone" });
  });

  it("shows the failure of a call that did not return a ticket", async () => {
    const session = new ViewSession(loaders().load);
    await session.answer(host(), failed);
    expect(session.phase.kind).toBe("error");
  });

  it("opens Mirno and says what went wrong when it did not", async () => {
    const session = new ViewSession(loaders().load);
    expect(await session.openTab(host(), "art_1")).toBeNull();
    const broken: HostPort = {
      canCallTools: true,
      callTool: () => Promise.reject(new Error("No link.")),
    };
    expect(await session.openTab(broken, "art_1")).toBe("Mirno was not opened. No link.");
    expect(
      await session.openTab({ canCallTools: true, callTool: async () => failed }, "art_1"),
    ).toEqual(expect.any(String));
  });
});
