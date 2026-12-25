import {
  ENVIRONMENTS,
  isStrictEnvironment,
  type Outcome,
  type Provider,
  type Request,
  type Response,
  type ServiceEvent,
} from "@mirno/contracts";
import { beforeAll, describe, expect, it } from "vitest";
import { fixture } from "../testing/fixtures";
import { createMemoryTransport } from "../testing/memory-transport";
import { BridgeTransport } from "../transport/bridge";
import { SIMULATOR_ID, STEPS, type Context } from "./steps";
import { isKnown, KNOWN_DIFFERENCES } from "./known";
import { differences, shapeOf, type Difference } from "./shape";

class OriginSocket extends WebSocket {
  constructor(url: string) {
    super(url, { headers: { Origin: environment?.["MIRNO_PARITY_ORIGIN"] } } as never);
  }
}

interface Side {
  name: "memory" | "service";
  send(request: Request): Promise<Outcome>;
  events: ServiceEvent[];
  close(): void;
}

const environment = (globalThis as { process?: { env: Record<string, string | undefined> } })
  .process?.env;

function required(name: string): string {
  const value = environment?.[name];
  if (!value) throw new Error(`${name} is not set. Run this with \`pnpm test:parity\`.`);
  return value;
}

async function startService(): Promise<Side> {
  const transport = new BridgeTransport({
    url: required("MIRNO_PARITY_URL"),
    token: required("MIRNO_PARITY_TOKEN"),
    socket: OriginSocket,
  });
  await transport.connect();
  const events: ServiceEvent[] = [];
  await transport.subscribe((event) => events.push(event));
  return {
    name: "service",
    send: (request) => transport.send(request),
    events,
    close: () => transport.close(),
  };
}

/** The only agent of the service that is compared: it needs no program and no account. */
const SIMULATOR: Provider = {
  id: SIMULATOR_ID,
  name: "Simulated agent",
  status: { kind: "ready", version: "0.1.0" },
  capabilities: { resume: false, partialText: true, interrupt: true, isolated: true },
  program: null,
  setup: null,
  leavesDevice: false,
  models: [],
  disclosure: null,
  examples: ["Which country gained the most signups last week?"],
};

async function startMemory(): Promise<Side> {
  // The service starts in a new folder, so nothing was said yet.
  const seed = { ...fixture("fresh").seed, providers: [SIMULATOR], threads: [] };
  const transport = createMemoryTransport(seed, { agentDelayMs: 0 });
  const events: ServiceEvent[] = [];
  await transport.subscribe((event) => events.push(event));
  return { name: "memory", send: (request) => transport.send(request), events, close: () => {} };
}

const messageOf = (answer: { error: unknown }): string =>
  (answer.error as { message?: string }).message ?? "";

type Answer = { kind: "ok"; response: Response } | { kind: "error"; code: string; error: unknown };

function answerOf(outcome: Outcome): Answer {
  return outcome.kind === "ok"
    ? { kind: "ok", response: outcome.response }
    : { kind: "error", code: outcome.error.code, error: outcome.error };
}

const settle = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

interface Run {
  side: Side;
  context: Context;
  answers: Map<string, Answer>;
  eventKinds: Map<string, string[]>;
}

async function run(side: Side): Promise<Run> {
  const context: Context = { ids: {}, side: side.name };
  const answers = new Map<string, Answer>();
  const eventKinds = new Map<string, string[]>();
  for (const step of STEPS) {
    const before = side.events.length;
    const request = step.request(context);
    const answer = answerOf(await side.send(request));
    answers.set(step.name, answer);
    if (step.settleMs) await settle(step.settleMs);
    if (answer.kind === "ok") step.capture?.(answer.response, context, side.events.slice(before));
    eventKinds.set(
      step.name,
      side.events
        .slice(before)
        .map((event) =>
          event.kind === "query" || event.kind === "agent"
            ? `${event.kind}:${event.event.kind}`
            : event.kind,
        ),
    );
  }
  return { side, context, answers, eventKinds };
}

let memory: Run;
let service: Run;

beforeAll(async () => {
  const sides = [await startMemory(), await startService()] as const;
  memory = await run(sides[0]);
  service = await run(sides[1]);
  for (const side of sides) side.close();
}, 120_000);

function compare(step: string): Difference[] {
  const mine = memory.answers.get(step);
  const theirs = service.answers.get(step);
  if (!mine || !theirs) throw new Error(`no answer for ${step}`);
  if (mine.kind !== theirs.kind) {
    return [
      {
        path: "$",
        memory: mine.kind === "error" ? `error ${mine.code}` : "ok",
        service: theirs.kind === "error" ? `error ${theirs.code}` : "ok",
      },
    ];
  }
  if (mine.kind === "error" && theirs.kind === "error") {
    const found = differences(shapeOf({ code: mine.code }), shapeOf({ code: theirs.code }));
    // What a refusal says is part of the answer, so the words must agree too.
    return mine.code === theirs.code && messageOf(mine) !== messageOf(theirs)
      ? [...found, { path: "$.message", memory: messageOf(mine), service: messageOf(theirs) }]
      : found;
  }
  if (mine.kind === "ok" && theirs.kind === "ok") {
    const found = differences(shapeOf(mine.response), shapeOf(theirs.response));
    const events = !STEPS.find((candidate) => candidate.name === step)?.compareEvents
      ? []
      : differences(
          shapeOf([...new Set(memory.eventKinds.get(step) ?? [])].sort()),
          shapeOf([...new Set(service.eventKinds.get(step) ?? [])].sort()),
        );
    const exact = STEPS.find((candidate) => candidate.name === step)?.exact;
    const values =
      exact && JSON.stringify(exact(mine.response)) !== JSON.stringify(exact(theirs.response))
        ? [
            {
              path: "$.exact",
              memory: JSON.stringify(exact(mine.response)),
              service: JSON.stringify(exact(theirs.response)),
            },
          ]
        : [];
    return [
      ...found,
      ...values,
      ...events.map((d) => ({ ...d, path: `events${d.path.slice(1)}` })),
    ];
  }
  return [];
}

const matched = new Set<string>();

function unexplained(found: Difference[]): Difference[] {
  return found.filter((difference) => {
    const known = isKnown(difference.path);
    if (known) matched.add(known.path);
    return !known;
  });
}

describe("the in-memory service answers like the real one", () => {
  for (const step of STEPS) {
    it(step.name, () => {
      const found = unexplained(compare(step.name));
      expect(
        found.map((d) => `${step.name} | ${d.path}: memory ${d.memory}, service ${d.service}`),
      ).toEqual([]);
    });
  }

  /** The windows and the service each have a table of this, in `vocabulary.ts` and `environment.rs`. */
  it("agrees on which environments are strict", () => {
    const answer = service.answers.get("bootstrap");
    if (answer?.kind !== "ok" || answer.response.kind !== "bootstrap") throw new Error("no answer");
    const strict = new Map(
      answer.response.connections.map((c) => [c.environment, c.permission !== "reviewChanges"]),
    );
    expect(Object.fromEntries(strict)).toEqual(
      Object.fromEntries(ENVIRONMENTS.map((e) => [e, isStrictEnvironment(e)])),
    );
  });

  it("lists no difference that has gone away", () => {
    const stale = KNOWN_DIFFERENCES.filter((known) => !matched.has(known.path));
    expect(stale.map((known) => known.path)).toEqual([]);
  });
});
