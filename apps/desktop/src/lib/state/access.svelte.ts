import {
  toServiceError,
  type AccessDecision,
  type AccessRequest,
  type AccessRequestId,
  type ConnectionId,
  type Grant,
  type ServiceError,
  type ThreadId,
} from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import { shortcutLabel } from "../shortcuts";
import type { StateHost, StillWanted } from "./host";
import { upsertById, type Workspace } from "./workspace.svelte";

export interface AccessCardState {
  request: AccessRequest;
  decision: AccessDecision;
  /** Allow was pressed and the service is waiting for the person to confirm natively. */
  confirming: boolean;
  /** Last failure from the service, shown on the card. */
  error: ServiceError | null;
  /** Null for a paired program, which has no conversation here. */
  threadId: ThreadId | null;
}

type AccessHost = Pick<
  StateHost,
  "client" | "workspace" | "shown" | "report" | "connection" | "providers"
>;

/**
 * What agents and programs asked for and what they were given: the access cards with the decision
 * each has reached, and the grants of each project.
 */
export class AccessState {
  readonly #host: AccessHost;
  cards = $state.raw<AccessCardState[]>([]);

  /** Decisions that arrived before their request. */
  readonly #early = new Map<AccessRequestId, AccessDecision>();

  constructor(host: AccessHost) {
    this.#host = host;
  }

  /** The grants of the project in front. */
  get grants(): Grant[] {
    return this.#host.workspace.grants;
  }

  /** Questions of paired programs that wait for an answer, the oldest first. */
  get ofPrograms(): AccessCardState[] {
    return this.cards.filter((c) => c.threadId === null && c.decision === "pending");
  }

  /** Whether the agent of this conversation waits for a decision. */
  waitsIn(threadId: ThreadId): boolean {
    return this.cards.some((c) => c.threadId === threadId && c.decision === "pending");
  }

  /**
   * The question to answer next: one of the conversation in front, then one of a program, which
   * lies over the work, then the oldest anywhere.
   */
  get next(): AccessCardState | null {
    const open = this.cards.filter((c) => c.decision === "pending");
    const { activeThreadId } = this.#host.workspace;
    return (
      open.find((c) => c.threadId !== null && c.threadId === activeThreadId) ??
      open.find((c) => c.threadId === null) ??
      open[0] ??
      null
    );
  }

  /** Every question of a paired program that is open now. One that is not among them has ended. */
  programsAsk(requests: AccessRequest[]): void {
    const open = new Set(requests.map((request) => request.id));
    for (const card of this.ofPrograms)
      if (!open.has(card.request.id)) this.resolved(card.request.id, "expired");
    for (const request of requests) this.requested(request, null);
  }

  async load(workspace: Workspace, stillWanted: StillWanted): Promise<void> {
    const { projectId } = workspace;
    if (!projectId) return;
    const grants = await workspace.arrivals.grants.fetch(
      async () => (await this.#host.client.request({ kind: "listGrants", projectId })).grants,
    );
    if (stillWanted()) workspace.grants = grants;
  }

  /** A grant was made, changed or ended. Grants of a project that was never shown are ignored. */
  grantChanged(grant: Grant): void {
    const workspace = this.#host.shown(grant.projectId);
    if (!workspace) return;
    workspace.grants = upsertById(workspace.grants, grant);
    workspace.arrivals.grants.arrived(grant);
  }

  requested(
    request: AccessRequest,
    threadId: ThreadId | null,
    decision: AccessDecision = "pending",
  ): void {
    const known = this.#early.get(request.id);
    this.#early.delete(request.id);
    const existing = this.cards.find((c) => c.request.id === request.id);
    if (existing) return;
    this.cards = [
      ...this.cards,
      { request, decision: known ?? decision, confirming: false, error: null, threadId },
    ];
    if ((known ?? decision) === "pending") {
      const connection = this.#host.connection(request.target.connectionId);
      announcer.say(
        `${this.whoAsks(request)} is asking for access to ${connection?.name ?? "a connection"}. ${shortcutLabel("answerAccess")} goes to the answer.`,
        "assertive",
      );
    }
  }

  /** A program by its name, and an agent by the name the person chose it by. */
  whoAsks({ actor, providerName }: AccessRequest): string {
    if (actor.kind === "externalClient") return actor.name;
    const known = actor.kind === "agent" ? this.#host.providers.find(actor.providerId) : null;
    return known?.name ?? providerName ?? "An agent";
  }

  /** Only an AccessResolved event, or a cancelled confirmation, ends the waiting state. */
  resolved(requestId: AccessRequestId, decision: AccessDecision): void {
    if (!this.cards.some((c) => c.request.id === requestId)) {
      this.#early.set(requestId, decision);
      return;
    }
    this.cards = this.cards.map((c) =>
      c.request.id === requestId ? { ...c, decision, confirming: false, error: null } : c,
    );
  }

  setConfirming(requestId: AccessRequestId, confirming: boolean): void {
    this.cards = this.cards.map((c) =>
      c.request.id === requestId ? { ...c, confirming, error: null } : c,
    );
  }

  fail(requestId: AccessRequestId, error: ServiceError): void {
    this.cards = this.cards.map((c) =>
      c.request.id === requestId ? { ...c, confirming: false, error } : c,
    );
  }

  get(requestId: AccessRequestId): AccessCardState | undefined {
    return this.cards.find((c) => c.request.id === requestId);
  }

  /** Open requests for a connection that was removed cannot be answered any more. */
  connectionRemoved(connectionId: ConnectionId, name: string): void {
    for (const card of this.cards) {
      if (card.request.target.connectionId === connectionId && card.decision === "pending") {
        this.fail(card.request.id, {
          code: "NOT_FOUND",
          message: `${name} was removed, so there is nothing to allow.`,
        });
      }
    }
  }

  /**
   * Allow only asks. The service then shows a native confirmation, and the response can take as long
   * as the person does, so there is no timeout. The card shows Allowed only when the service says so.
   */
  async resolve(
    requestId: AccessRequestId,
    allow: boolean,
    deniedColumns: string[],
  ): Promise<void> {
    if (allow) this.setConfirming(requestId, true);
    try {
      const response = await this.#host.client.request({
        kind: "resolveAccess",
        accessRequestId: requestId,
        allow,
        deniedColumns,
      });
      if (!allow || response.grant === null) this.resolved(requestId, "denied");
    } catch (error) {
      this.fail(requestId, toServiceError(error));
    }
  }

  async revokeGrant(grantId: string): Promise<void> {
    try {
      const response = await this.#host.client.request({ kind: "revokeGrant", grantId });
      this.grantChanged(response.grant);
    } catch (error) {
      this.#host.report(error);
    }
  }
}
