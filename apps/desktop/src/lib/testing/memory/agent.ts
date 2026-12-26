import {
  assertNever,
  type ActiveTurn,
  type Cell,
  type Message,
  type MessagePart,
  type Proposal,
  type ServiceError,
  type Subject,
  type ToolActivity,
  type ToolCall,
} from "@mirno/contracts";
import { stepsAbout, stepsToChange } from "./about";
import type { AccessDesk } from "./access";
import { chartOf } from "./chart";
import { Failure, sleep } from "./failure";
import type { QueryEngine } from "./queries";
import { fillText, scenarioFor, type Scenario, type ScenarioStep, type ToolSpec } from "./scenario";
import type { MemoryState } from "./state";

interface Turn {
  readonly active: ActiveTurn;
  stopped: boolean;
}

type Outcome = "completed" | "stopped" | "failed";

/** What a tool does while it runs, in the words of the service. */
const DOING: Record<ToolCall["tool"], string> = {
  list_targets: "Listing targets",
  search_schema: "Searching table definitions",
  describe_table: "Reading a table definition",
  show_relationships: "Looking up how tables connect",
  suggest_area_names: "Suggesting names",
  run_read_query: "Running a query",
  explain_query: "Explaining a query",
  show_result: "Preparing a result",
  open_workspace: "Opening a workspace tab",
  propose_change: "Drafting a change proposal",
};

/** Plays a scenario as an agent turn: events in order, the message kept as it grows. */
export class SimulatedAgent {
  readonly #state: MemoryState;
  readonly #queries: QueryEngine;
  readonly #access: AccessDesk;
  readonly #turns = new Map<string, Turn>();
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

  /** The answer being written in a thread, as the service reports it. */
  activeTurn(threadId: string): ActiveTurn | null {
    const turn = this.#turns.get(threadId);
    return turn ? { ...turn.active } : null;
  }

  async converse(
    threadId: string,
    connectionId: string,
    providerId: string,
    question: Message,
    text: string,
    attachments: readonly string[],
    about: Subject | null = null,
  ): Promise<void> {
    const state = this.#state;
    const connection = state.connectionOf(connectionId);
    const messageId = state.id("msg");
    const turnId = state.id("turn");
    const parts: MessagePart[] = [];
    const base = { turnId, threadId, messageId };
    const turn: Turn = { active: { turnId, messageId, change: 0 }, stopped: false };
    const provider = state.providers.find((p) => p.id === providerId);
    const values: Record<string, string> = { connection: connection.name };
    let failure: ServiceError = { code: "INTERNAL", message: "The query failed." };

    const record = (): void => {
      const list = state.messages.get(threadId) ?? [];
      const message: Message = {
        id: messageId,
        threadId,
        role: "agent",
        providerId,
        author: provider?.name ?? providerId,
        target: state.targetOf(connection),
        parts: structuredClone(parts),
        createdAt: new Date().toISOString(),
      };
      state.messages.set(threadId, [...list.filter((m) => m.id !== messageId), message]);
    };
    /** Changes the message and returns the number of the change. */
    const change = (how: () => void): number => {
      how();
      record();
      return ++turn.active.change;
    };
    const say = async (words: string): Promise<void> => {
      for (const word of words.split(/(?<=\s)/)) {
        if (turn.stopped) return;
        const number = change(() => {
          const last = parts.at(-1);
          if (last?.kind === "text") last.text += word;
          else parts.push({ kind: "text", text: word });
        });
        state.emit({
          kind: "agent",
          event: { kind: "textDelta", ...base, change: number, text: word },
        });
        if (state.options.agentDelayMs > 0) await sleep(state.options.agentDelayMs);
      }
    };
    const finish = (outcome: Outcome, error: ServiceError | null = null): void => {
      record();
      this.#turns.delete(threadId);
      state.emit({ kind: "agent", event: { kind: "turnFinished", ...base, outcome, error } });
    };
    const showTool = (call: ToolSpec, callId: string, status: ToolActivity["state"]): void => {
      const summary = status === "running" ? DOING[call.tool] : call.summary;
      const activity: ToolActivity = { callId, ...call, summary, state: status };
      const number = change(() => {
        if (status === "running") parts.push({ kind: "tool", activity });
        else parts[parts.length - 1] = { kind: "tool", activity };
      });
      state.emit({ kind: "agent", event: { kind: "tool", ...base, change: number, activity } });
    };

    const show = (part: MessagePart): void => {
      const number = change(() => parts.push(part));
      state.emit({ kind: "agent", event: { kind: "part", ...base, change: number, part } });
    };

    const play = async (step: ScenarioStep): Promise<Outcome | null> => {
      switch (step.kind) {
        case "say":
          await say(fillText(step.text, values));
          return null;
        case "requireAccess": {
          if (
            !this.#access.needsGrant(connection, providerId) ||
            this.#access.hasGrant(connection.id, threadId)
          )
            return null;
          const { request, decision } = this.#access.request(
            connection,
            threadId,
            providerId,
            step,
          );
          if (!this.#access.asksPerson(connection)) return null;
          change(() => parts.push({ kind: "access", request, decision: "pending" }));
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
          change(() => {
            if (at >= 0)
              parts[at] = { kind: "access", request, decision: allowed ? "allowed" : "denied" };
          });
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
        case "map": {
          const callId = state.id("call");
          showTool(step.call, callId, "running");
          await sleep(state.options.agentDelayMs);
          showTool(step.call, callId, "succeeded");
          const { asked, tables } = step;
          show({ kind: "map", connectionId: connection.id, asked, tables });
          return null;
        }
        case "areaNames": {
          const callId = state.id("call");
          showTool(step.call, callId, "running");
          await sleep(state.options.agentDelayMs);
          showTool(step.call, callId, "succeeded");
          show({ kind: "areaNames", connectionId: connection.id, names: step.names });
          return null;
        }
        case "query": {
          const callId = state.id("call");
          showTool(step.call, callId, "running");
          const artifact = state.createArtifact(
            connection.id,
            threadId,
            step.title,
            step.sql,
            step.params ?? [],
          );
          let ran: { queryId: string; version: number };
          try {
            ran = await this.#queries.runQuery(artifact, step.sql, step.params ?? []);
          } catch (error) {
            showTool(step.call, callId, "failed");
            failure = failureOf(error);
            return "failed";
          }
          await this.#queries.untilEnded(ran.queryId);
          showTool(step.call, callId, "succeeded");
          show({
            kind: "artifact",
            artifactId: artifact.id,
            version: ran.version,
            title: step.title,
          });
          Object.assign(values, firstRow(artifact.id, ran.version, state));
          return null;
        }
        case "propose": {
          const callId = state.id("call");
          showTool(step.call, callId, "running");
          const { title, intent, sql } = step;
          const proposal: Proposal = {
            id: state.id("prp"),
            threadId,
            actor: { kind: "agent", providerId, threadId },
            target: state.targetOf(connection),
            title,
            intent,
            proposedSql: sql,
            reverts: null,
            testOf: null,
            state: { kind: "draft" },
            createdAt: new Date().toISOString(),
          };
          state.proposals = [...state.proposals, proposal];
          state.emit({ kind: "proposal", proposal });
          showTool(step.call, callId, "succeeded");
          show({ kind: "proposal", proposalId: proposal.id, title });
          return null;
        }
        case "chart": {
          const from = attachments[0];
          const made = from ? chartOf(state, from, text) : null;
          if (!made) {
            await say(step.nothing);
            return "completed";
          }
          const ended = await play({ ...step.access, kind: "requireAccess", tables: made.tables });
          if (ended) return ended;
          const callId = state.id("call");
          const call = { ...step.call, detail: made.sql };
          showTool(call, callId, "running");
          const { title, sql, params, chart } = made;
          const artifact = state.createArtifact(connection.id, threadId, title, sql, params);
          const ran = await this.#queries.runQuery(artifact, sql, params, made.data);
          await this.#queries.untilEnded(ran.queryId);
          const done = state.artifactOf(artifact.id);
          state.putArtifact({
            ...done,
            versions: done.versions.map((v) => (v.version === ran.version ? { ...v, chart } : v)),
          });
          showTool(call, callId, "succeeded");
          show({ kind: "artifact", artifactId: artifact.id, version: ran.version, title });
          return null;
        }
        default:
          assertNever(step, "scenario step");
          return null;
      }
    };

    record();
    this.#turns.set(threadId, turn);
    state.emit({ kind: "agent", event: { kind: "turnStarted", ...base, providerId, question } });
    await sleep(0);
    // A table that comes with a tab only says where the rows of the tab are from.
    const steps =
      about && attachments.length === 0
        ? stepsAbout(state, about)
        : (stepsToChange(state, connection, attachments[0], text) ??
          scenarioFor(text, attachments.length > 0, this.#scenarios).steps);
    for (const step of steps) {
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
