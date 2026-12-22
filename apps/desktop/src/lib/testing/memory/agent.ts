import {
  assertNever,
  type Cell,
  type Message,
  type MessagePart,
  type ServiceError,
  type ToolActivity,
} from "@mirno/contracts";
import type { AccessDesk } from "./access";
import { Failure, sleep } from "./failure";
import type { QueryEngine } from "./queries";
import { fillText, scenarioFor, type Scenario, type ScenarioStep, type ToolSpec } from "./scenario";
import type { MemoryState } from "./state";

type Outcome = "completed" | "stopped" | "failed";

/** Plays a scenario as an agent turn: events in order, the message kept as it grows. */
export class SimulatedAgent {
  readonly #state: MemoryState;
  readonly #queries: QueryEngine;
  readonly #access: AccessDesk;
  readonly #turns = new Map<string, { stopped: boolean }>();
  readonly #scenarios: readonly Scenario[] | undefined;

  constructor(
    state: MemoryState,
    queries: QueryEngine,
    access: AccessDesk,
    scenarios?: readonly Scenario[],
  ) {
    this.#state = state;
    this.#queries = queries;
    this.#access = access;
    this.#scenarios = scenarios;
  }

  stop(threadId: string): void {
    const turn = this.#turns.get(threadId);
    if (turn) turn.stopped = true;
  }

  async converse(
    threadId: string,
    connectionId: string,
    providerId: string,
    text: string,
  ): Promise<void> {
    const state = this.#state;
    const turn = { stopped: false };
    this.#turns.set(threadId, turn);
    const connection = state.connectionOf(connectionId);
    const messageId = state.id("msg");
    const turnId = state.id("turn");
    const parts: MessagePart[] = [];
    const base = { turnId, threadId, messageId };
    const provider = state.providers.find((p) => p.id === providerId);
    const values: Record<string, string> = { connection: connection.name };
    let failure: ServiceError = { code: "INTERNAL", message: "The query failed." };

    const record = (): void => {
      const list = state.messages.get(threadId) ?? [];
      const message: Message = {
        id: messageId,
        threadId,
        role: "agent",
        author: provider?.name ?? providerId,
        target: state.targetOf(connection),
        parts: [...parts],
        createdAt: new Date().toISOString(),
      };
      state.messages.set(threadId, [...list.filter((m) => m.id !== messageId), message]);
    };
    const say = async (words: string): Promise<void> => {
      for (const word of words.split(/(?<=\s)/)) {
        if (turn.stopped) return;
        const last = parts.at(-1);
        if (last?.kind === "text") last.text += word;
        else parts.push({ kind: "text", text: word });
        record();
        state.emit({ kind: "agent", event: { kind: "textDelta", ...base, text: word } });
        if (state.options.agentDelayMs > 0) await sleep(state.options.agentDelayMs);
      }
    };
    const finish = (outcome: Outcome, error: ServiceError | null = null): void => {
      record();
      state.emit({ kind: "agent", event: { kind: "turnFinished", ...base, outcome, error } });
      this.#turns.delete(threadId);
    };
    const showTool = (call: ToolSpec, callId: string, status: ToolActivity["state"]): void => {
      const activity: ToolActivity = { callId, ...call, state: status };
      if (status === "running") parts.push({ kind: "tool", activity });
      else parts[parts.length - 1] = { kind: "tool", activity };
      state.emit({ kind: "agent", event: { kind: "tool", ...base, activity } });
    };

    const play = async (step: ScenarioStep): Promise<Outcome | null> => {
      switch (step.kind) {
        case "say":
          await say(fillText(step.text, values));
          return null;
        case "requireAccess": {
          if (!this.#access.needsGrant(connection) || this.#access.hasGrant(connection.id))
            return null;
          const { request, decision } = this.#access.request(
            connection,
            threadId,
            providerId,
            step,
          );
          parts.push({ kind: "access", request, decision: "pending" });
          record();
          state.emit({ kind: "agent", event: { kind: "accessRequested", ...base, request } });
          const allowed = await Promise.race([
            decision,
            new Promise<boolean>((resolve) => {
              const check = setInterval(() => {
                if (turn.stopped) {
                  clearInterval(check);
                  resolve(false);
                }
              }, 20);
            }),
          ]);
          const at = parts.findIndex((p) => p.kind === "access" && p.request.id === request.id);
          if (at >= 0)
            parts[at] = { kind: "access", request, decision: allowed ? "allowed" : "denied" };
          if (turn.stopped) return "stopped";
          if (allowed) return null;
          await say(fillText(step.refusedText, values));
          return "completed";
        }
        case "tool": {
          const callId = state.id("call");
          showTool(step.call, callId, "running");
          await sleep(state.options.agentDelayMs);
          showTool(step.call, callId, "succeeded");
          return null;
        }
        case "query": {
          const callId = state.id("call");
          showTool(step.call, callId, "running");
          const artifact = state.createArtifact(connection.id, threadId, step.title, step.sql, []);
          let ran: { queryId: string; version: number };
          try {
            ran = await this.#queries.runQuery(artifact, step.sql, []);
          } catch (error) {
            showTool(step.call, callId, "failed");
            failure = failureOf(error);
            return "failed";
          }
          await this.#queries.untilEnded(ran.queryId);
          showTool(step.call, callId, "succeeded");
          const part: MessagePart = {
            kind: "artifact",
            artifactId: artifact.id,
            version: ran.version,
            title: step.title,
          };
          parts.push(part);
          state.emit({ kind: "agent", event: { kind: "part", ...base, part } });
          Object.assign(values, firstRow(artifact.id, ran.version, state));
          return null;
        }
        default:
          assertNever(step, "scenario step");
          return null;
      }
    };

    state.emit({ kind: "agent", event: { kind: "turnStarted", ...base, providerId } });
    await sleep(0);
    const scenario = scenarioFor(text, this.#scenarios);
    for (const step of scenario.steps) {
      const ended = await play(step);
      if (ended === "failed") return finish("failed", failure);
      if (ended) return finish(ended);
    }
    finish(turn.stopped ? "stopped" : "completed");
  }
}

function failureOf(error: unknown): ServiceError {
  return error instanceof Failure
    ? error.detail
    : { code: "INTERNAL", message: "The query failed." };
}

/** The first row of a finished version, by column id, as text. */
function firstRow(artifactId: string, version: number, state: MemoryState): Record<string, string> {
  const result = state.artifacts
    .get(artifactId)
    ?.versions.find((v) => v.version === version)?.result;
  const row: Cell[] | undefined = result ? state.results.get(result.resultId)?.[0]?.[0] : undefined;
  const values: Record<string, string> = {};
  result?.columns.forEach((column, at) => {
    const cell = row?.[at];
    if (cell && "v" in cell) values[column.id] = String(cell.v);
  });
  return values;
}
