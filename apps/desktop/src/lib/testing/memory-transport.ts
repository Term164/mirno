import type { Outcome, Request, Response, ServiceEvent, Transport } from "@mirno/contracts";
import { AccessDesk } from "./memory/access";
import { SimulatedAgent } from "./memory/agent";
import { Failure, failureOutcome } from "./memory/failure";
import { answer } from "./memory/handlers";
import { QueryEngine } from "./memory/queries";
import type { Scenario } from "./memory/scenario";
import { MemoryState, type MemoryOptions, type MemorySeed } from "./memory/state";

export { analyze } from "./memory/analyze";
export { defaultMemoryOptions, type MemoryOptions, type MemorySeed } from "./memory/state";
export { scenarios, type Scenario, type ScenarioStep } from "./memory/scenario";

/** The service in memory: its state, with the parts that run queries, agents and access on it. */
export class MemoryService extends MemoryState {
  readonly queries: QueryEngine;
  readonly access: AccessDesk;
  readonly agent: SimulatedAgent;

  constructor(
    seed: MemorySeed,
    options: Partial<MemoryOptions> = {},
    scenarios?: readonly Scenario[],
  ) {
    super(seed, options);
    this.queries = new QueryEngine(this);
    this.access = new AccessDesk(this);
    for (const request of seed.accessRequests ?? []) void this.access.open(request);
    this.agent = new SimulatedAgent(this, this.queries, this.access, scenarios);
  }

  /** Batches the consumer has not acknowledged yet, by query. */
  get unacknowledged(): ReadonlyMap<string, ReadonlySet<number>> {
    return this.queries.unacknowledged;
  }

  handle(request: Request): Promise<Response> {
    return answer(this, request);
  }
}

export interface MemoryTransport extends Transport {
  readonly service: MemoryService;
}

export function createMemoryTransport(
  seed: MemorySeed,
  options: Partial<MemoryOptions> = {},
  scenarios?: readonly Scenario[],
): MemoryTransport {
  const service = new MemoryService(seed, options, scenarios);
  return {
    service,
    async send(request: Request): Promise<Outcome> {
      try {
        return { kind: "ok", response: await service.handle(request) };
      } catch (error) {
        if (error instanceof Failure) return { kind: "error", error: error.detail };
        return failureOutcome("INTERNAL", "The in-memory service failed.");
      }
    },
    async subscribe(listener: (event: ServiceEvent) => void) {
      service.listeners.add(listener);
      return () => {
        service.listeners.delete(listener);
      };
    },
  };
}
