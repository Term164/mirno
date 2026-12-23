import { isGrantActive } from "../../rules/grants";
import {
  defaults,
  type AccessRequest,
  type Actor,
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
    return this.#state.grants.some((g) => g.connectionId === connectionId && isGrantActive(g, now));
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
    return { request, decision: this.open(request) };
  }

  /** Waits for a person to answer. */
  open(request: AccessRequest): Promise<boolean> {
    return new Promise<boolean>((settle) => {
      this.#waiting.set(request.id, { settle, settled: false, request });
    });
  }

  /** Open questions of paired programs. Those of agents are part of their conversation. */
  get ofPrograms(): AccessRequest[] {
    return [...this.#waiting.values()]
      .filter((w) => !w.settled && w.request.actor.kind === "externalClient")
      .map((w) => w.request);
  }

  /** A program was removed. It keeps no access, and its questions end. */
  clientRemoved(clientId: string): void {
    const state = this.#state;
    const isIts = (actor: Actor) => actor.kind === "externalClient" && actor.clientId === clientId;
    for (const waiting of this.#waiting.values()) {
      if (waiting.settled || !isIts(waiting.request.actor)) continue;
      waiting.settled = true;
      const requestId = waiting.request.id;
      state.emit({
        kind: "agent",
        event: { kind: "accessResolved", requestId, decision: "expired" },
      });
      waiting.settle(false);
    }
    state.grants = state.grants.map((grant) => {
      if (grant.revokedAt || !isIts(grant.actor)) return grant;
      const ended = { ...grant, revokedAt: new Date().toISOString() };
      state.emit({ kind: "grant", grant: ended });
      return ended;
    });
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
