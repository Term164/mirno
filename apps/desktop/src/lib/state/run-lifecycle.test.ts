import { describe, expect, it } from "vitest";
import { IDLE, isBusy, nextRun, queryOf, type RunEvent, type RunState } from "./run-lifecycle";

const starting = (abandoned: "none" | "stop" | "close" = "none"): RunState => ({
  kind: "starting",
  abandoned,
});
const running: RunState = { kind: "running", queryId: "q1" };
const stopping: RunState = { kind: "stopping", queryId: "q1", closed: false };

const play = (from: RunState, ...events: RunEvent[]) =>
  events.reduce((step, event) => nextRun(step.state, event), {
    state: from,
    cancel: null as string | null,
  });

describe("a run", () => {
  it("goes from idle to starting to running to idle", () => {
    expect(nextRun(IDLE, { kind: "begin" }).state).toEqual(starting());
    expect(nextRun(starting(), { kind: "named", queryId: "q1", ended: false }).state).toEqual(
      running,
    );
    expect(nextRun(running, { kind: "ended", queryId: "q1" }).state).toEqual(IDLE);
  });

  it("ignores a second Run while one is under way", () => {
    for (const state of [starting(), running, stopping]) {
      expect(nextRun(state, { kind: "begin" })).toEqual({ state, cancel: null });
    }
  });

  it("ignores events that do not apply to idle", () => {
    for (const event of [
      { kind: "stop" },
      { kind: "close" },
      { kind: "ended", queryId: "q1" },
      { kind: "named", queryId: "q1", ended: false },
      { kind: "abandoned" },
      { kind: "stopFailed", queryId: "q1" },
    ] as const) {
      expect(nextRun(IDLE, event)).toEqual({ state: IDLE, cancel: null });
    }
  });

  it("is idle again when the query had already ended before the service named it", () => {
    expect(nextRun(starting(), { kind: "named", queryId: "q1", ended: true }).state).toEqual(IDLE);
    expect(nextRun(starting("stop"), { kind: "named", queryId: "q1", ended: true })).toEqual({
      state: IDLE,
      cancel: null,
    });
    expect(nextRun(starting("close"), { kind: "named", queryId: "q1", ended: true })).toEqual({
      state: IDLE,
      cancel: null,
    });
  });

  it("goes back to idle when the run never reached the service or was refused", () => {
    expect(nextRun(starting(), { kind: "abandoned" }).state).toEqual(IDLE);
    expect(nextRun(starting("stop"), { kind: "abandoned" }).state).toEqual(IDLE);
    expect(nextRun(starting("close"), { kind: "abandoned" }).state).toEqual(IDLE);
  });

  describe("stop", () => {
    it("asks the service to stop a running query once", () => {
      const step = nextRun(running, { kind: "stop" });
      expect(step).toEqual({ state: stopping, cancel: "q1" });
      expect(nextRun(stopping, { kind: "stop" })).toEqual({ state: stopping, cancel: null });
    });

    it("is remembered until the service names the query, then stops it", () => {
      const step = play(IDLE, { kind: "begin" }, { kind: "stop" });
      expect(step.state).toEqual(starting("stop"));
      expect(nextRun(step.state, { kind: "named", queryId: "q2", ended: false })).toEqual({
        state: { kind: "stopping", queryId: "q2", closed: false },
        cancel: "q2",
      });
    });

    it("goes back to running when the stop request fails", () => {
      expect(nextRun(stopping, { kind: "stopFailed", queryId: "q1" }).state).toEqual(running);
      expect(nextRun(stopping, { kind: "stopFailed", queryId: "other" }).state).toEqual(stopping);
    });

    it("does nothing when nothing runs", () => {
      expect(nextRun(IDLE, { kind: "stop" })).toEqual({ state: IDLE, cancel: null });
    });
  });

  describe("close", () => {
    it("stops a running query when the tab closes", () => {
      expect(nextRun(running, { kind: "close" })).toEqual({ state: running, cancel: "q1" });
    });

    it("does not ask again for a query that is already being stopped", () => {
      expect(nextRun(stopping, { kind: "close" })).toEqual({
        state: { ...stopping, closed: true },
        cancel: null,
      });
    });

    it("asks again when that request failed, because nobody else can", () => {
      const step = play(stopping, { kind: "close" }, { kind: "stopFailed", queryId: "q1" });
      expect(step).toEqual({ state: running, cancel: "q1" });
    });

    it("is remembered until the service names the query, then stops it", () => {
      const step = play(IDLE, { kind: "begin" }, { kind: "close" });
      expect(step.state).toEqual(starting("close"));
      expect(nextRun(step.state, { kind: "named", queryId: "q3", ended: false })).toEqual({
        state: { kind: "stopping", queryId: "q3", closed: true },
        cancel: "q3",
      });
    });

    it("stays a close when Stop is pressed afterwards", () => {
      const step = play(IDLE, { kind: "begin" }, { kind: "close" }, { kind: "stop" });
      expect(step.state).toEqual(starting("close"));
    });

    it("turns a stop into a close when the tab closes afterwards", () => {
      const step = play(IDLE, { kind: "begin" }, { kind: "stop" }, { kind: "close" });
      expect(step.state).toEqual(starting("close"));
    });
  });

  describe("the end of a query", () => {
    it("ignores the end of another query", () => {
      expect(nextRun(running, { kind: "ended", queryId: "other" }).state).toEqual(running);
      expect(nextRun(stopping, { kind: "ended", queryId: "other" }).state).toEqual(stopping);
    });

    it("does not end a run that has not been named yet", () => {
      expect(nextRun(starting(), { kind: "ended", queryId: "q1" }).state).toEqual(starting());
    });

    it("ends a stopping query", () => {
      expect(nextRun(stopping, { kind: "ended", queryId: "q1" }).state).toEqual(IDLE);
    });
  });

  it("tells whether it is busy and which query it holds", () => {
    expect(isBusy(IDLE)).toBe(false);
    expect([starting(), running, stopping].every(isBusy)).toBe(true);
    expect(queryOf(IDLE)).toBeNull();
    expect(queryOf(starting())).toBeNull();
    expect(queryOf(running)).toBe("q1");
    expect(queryOf(stopping)).toBe("q1");
  });
});
