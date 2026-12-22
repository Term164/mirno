import type { QueryId } from "@mirno/contracts";

/**
 * What a person who closed or stopped a run before the service named it wants done once it is
 * named. Stop and close both end the query; close also means nobody is left to see it.
 */
export type Abandoned = "none" | "stop" | "close";

export type RunState =
  | { kind: "idle" }
  | { kind: "starting"; abandoned: Abandoned }
  | { kind: "running"; queryId: QueryId }
  /** `closed` when nobody is left to press Stop again, should the request fail. */
  | { kind: "stopping"; queryId: QueryId; closed: boolean };

export type RunEvent =
  /** Run was pressed. */
  | { kind: "begin" }
  /** Stop was pressed. */
  | { kind: "stop" }
  /** The tab was closed. */
  | { kind: "close" }
  /** The service named the query. `ended` is true when its last event had already arrived. */
  | { kind: "named"; queryId: QueryId; ended: boolean }
  /** A request to stop the query failed, so it still runs. */
  | { kind: "stopFailed"; queryId: QueryId }
  /** The query finished, was cancelled or failed. */
  | { kind: "ended"; queryId: QueryId }
  /** The run never reached the service, or the service refused it. */
  | { kind: "abandoned" };

export interface RunStep {
  state: RunState;
  /** A query the caller must ask the service to stop now. */
  cancel: QueryId | null;
}

export const IDLE: RunState = { kind: "idle" };

const stay = (state: RunState): RunStep => ({ state, cancel: null });

/** The single place that decides what a run does next. It never touches the service. */
export function nextRun(state: RunState, event: RunEvent): RunStep {
  switch (state.kind) {
    case "idle":
      return event.kind === "begin" ? stay({ kind: "starting", abandoned: "none" }) : stay(state);
    case "starting":
      return fromStarting(state, event);
    case "running":
      return fromRunning(state, event);
    case "stopping":
      return fromStopping(state, event);
  }
}

function fromStarting(state: Extract<RunState, { kind: "starting" }>, event: RunEvent): RunStep {
  switch (event.kind) {
    case "stop":
      return stay(state.abandoned === "close" ? state : { kind: "starting", abandoned: "stop" });
    case "close":
      return stay({ kind: "starting", abandoned: "close" });
    case "named":
      if (event.ended) return stay({ kind: "idle" });
      if (state.abandoned === "none") return stay({ kind: "running", queryId: event.queryId });
      return {
        state: {
          kind: "stopping",
          queryId: event.queryId,
          closed: state.abandoned === "close",
        },
        cancel: event.queryId,
      };
    case "abandoned":
      return stay({ kind: "idle" });
    case "begin":
    case "stopFailed":
    case "ended":
      return stay(state);
  }
}

function fromRunning(state: Extract<RunState, { kind: "running" }>, event: RunEvent): RunStep {
  switch (event.kind) {
    case "stop":
      return {
        state: { kind: "stopping", queryId: state.queryId, closed: false },
        cancel: state.queryId,
      };
    case "close":
      return { state, cancel: state.queryId };
    case "ended":
      return event.queryId === state.queryId ? stay({ kind: "idle" }) : stay(state);
    case "begin":
    case "named":
    case "stopFailed":
    case "abandoned":
      return stay(state);
  }
}

function fromStopping(state: Extract<RunState, { kind: "stopping" }>, event: RunEvent): RunStep {
  switch (event.kind) {
    case "ended":
      return event.queryId === state.queryId ? stay({ kind: "idle" }) : stay(state);
    case "stopFailed":
      return event.queryId === state.queryId
        ? {
            state: { kind: "running", queryId: state.queryId },
            cancel: state.closed ? state.queryId : null,
          }
        : stay(state);
    case "close":
      return stay({ ...state, closed: true });
    case "begin":
    case "stop":
    case "named":
    case "abandoned":
      return stay(state);
  }
}

export const isBusy = (state: RunState): boolean => state.kind !== "idle";

/** The query a tab is running or stopping, if the service has named one. */
export function queryOf(state: RunState): QueryId | null {
  return state.kind === "running" || state.kind === "stopping" ? state.queryId : null;
}

/** The run is still starting, and the person already stopped it or closed its tab. */
export const isAbandoned = (state: RunState): boolean =>
  state.kind === "starting" && state.abandoned !== "none";
