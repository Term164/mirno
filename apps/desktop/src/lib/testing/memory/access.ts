import {
  defaults,
  type AccessRequest,
  type Connection,
  type Grant,
  type GrantAction,
  type TableRef,
} from "@mirno/contracts";
import { Failure, sleep } from "./failure";
import type { MemoryState } from "./state";

interface Waiting {
  settle: (allowed: boolean) => void;
  settled: boolean;
  request: AccessRequest;
}

/** Access requests an agent makes, and the simulated native confirmation that answers them. */
export class AccessDesk {
  readonly #state: MemoryState;
  readonly #waiting = new Map<string, Waiting>();

  constructor(state: MemoryState) {
    this.#state = state;
  }

  hasGrant(connectionId: string): boolean {
    const now = Date.now();
    return this.#state.grants.some(
      (g) => g.connectionId === connectionId && !g.revokedAt && Date.parse(g.expiresAt) > now,
    );
  }

  /** Local and sandbox targets are open to agents. Everything else needs a grant. */
  needsGrant(connection: Connection): boolean {
    return connection.environment !== "local" && connection.environment !== "sandbox";
  }

  request(
    connection: Connection,
    threadId: string,
    providerId: string,
    ask: { reason: string; actions: GrantAction[]; tables: TableRef[] },
  ): { request: AccessRequest; decision: Promise<boolean> } {
    const state = this.#state;
    const provider = state.providers.find((p) => p.id === providerId);
    const request: AccessRequest = {
      id: state.id("acc"),
      actor: { kind: "agent", providerId, threadId },
      target: state.targetOf(connection),
      actions: ask.actions,
      tables: ask.tables,
      reason: ask.reason,
      providerName: provider?.leavesDevice ? provider.name : null,
      leavesDevice: provider?.leavesDevice ?? false,
    };
    const decision = new Promise<boolean>((resolve) => {
      this.#waiting.set(request.id, { settle: resolve, settled: false, request });
    });
    return { request, decision };
  }

  async resolve(requestId: string, allow: boolean, deniedColumns: string[]): Promise<Grant | null> {
    const state = this.#state;
    const waiting = this.#waiting.get(requestId);
    if (!waiting || waiting.settled)
      throw new Failure({ code: "NOT_FOUND", message: "This request was already answered." });
    const deny = (): null => {
      waiting.settled = true;
      state.emit({
        kind: "agent",
        event: { kind: "accessResolved", requestId, decision: "denied" },
      });
      waiting.settle(false);
      return null;
    };
    if (!allow) return deny();
    if (state.options.confirmDelayMs > 0) await sleep(state.options.confirmDelayMs);
    if (waiting.settled) return null;
    if (state.options.confirmChoice === "cancel") return deny();
    waiting.settled = true;
    const { request } = waiting;
    const created = new Date();
    const grant: Grant = {
      id: state.id("grt"),
      actor: request.actor,
      projectId: request.target.projectId,
      connectionId: request.target.connectionId,
      revision: request.target.revision,
      actions: request.actions,
      tables: request.tables,
      deniedColumns,
      createdAt: created.toISOString(),
      expiresAt: new Date(
        created.getTime() + defaults.grants.defaultTtlSeconds * 1000,
      ).toISOString(),
      revokedAt: null,
    };
    state.grants = [...state.grants, grant];
    state.emit({ kind: "grant", grant });
    state.emit({
      kind: "agent",
      event: { kind: "accessResolved", requestId, decision: "allowed" },
    });
    waiting.settle(true);
    return grant;
  }
}
