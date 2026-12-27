import { isStrictEnvironment, type Proposal } from "@mirno/contracts";
import { dumpsFor } from "../../../rules/dump-tests";
import { isReviewable } from "../../../rules/proposal-state";
import { Failure } from "../failure";
import type { MemoryService } from "../../memory-transport";
import type { Handlers } from "./types";

const missing = () => new Failure({ code: "NOT_FOUND", message: "That proposal does not exist." });

const invalid = (message: string) => new Failure({ code: "INVALID_REQUEST", message });

function proposalOf(service: MemoryService, id: string): Proposal {
  const found = service.proposals.find((p) => p.id === id);
  if (!found) throw missing();
  return found;
}

export const reviewHandlers = {
  resolveAccess: async (service, request) => ({
    kind: "resolveAccess",
    grant: await service.access.resolve(
      request.accessRequestId,
      request.allow,
      request.deniedColumns,
    ),
  }),
  listGrants: (service, request) => ({
    kind: "listGrants",
    grants: service.grants.filter((g) => g.projectId === request.projectId),
  }),
  revokeGrant: (service, request) => {
    const found = service.grants.find((g) => g.id === request.grantId);
    if (!found) throw new Failure({ code: "NOT_FOUND", message: "That grant does not exist." });
    const next = { ...found, revokedAt: new Date().toISOString() };
    service.grants = service.grants.map((g) => (g.id === found.id ? next : g));
    service.emit({ kind: "grant", grant: next });
    return { kind: "revokeGrant", grant: next };
  },
  listProposals: (service, request) => ({
    kind: "listProposals",
    proposals: service.proposals.filter((p) => p.target.projectId === request.projectId),
  }),
  getProposal: (service, request) => ({
    kind: "getProposal",
    proposal: proposalOf(service, request.proposalId),
  }),
  discardProposal: (service, request) => {
    const found = proposalOf(service, request.proposalId);
    const next = { ...found, state: { kind: "discarded" as const } };
    service.proposals = service.proposals.map((p) => (p.id === found.id ? next : p));
    service.emit({ kind: "proposal", proposal: next });
    return { kind: "discardProposal", proposal: next };
  },
  copyProposal: (service, request) => {
    const found = proposalOf(service, request.proposalId);
    const connection = service.connectionOf(request.connectionId);
    const copy: Proposal = {
      ...found,
      id: service.id("prp"),
      testOf: null,
      target: service.targetOf(connection),
      state: { kind: "draft" },
      createdAt: new Date().toISOString(),
    };
    service.proposals = [...service.proposals, copy];
    return { kind: "copyProposal", proposal: copy };
  },
  testOnDump: (service, request) => {
    const change = proposalOf(service, request.proposalId);
    const connection = service.connectionOf(change.target.connectionId);
    if (!isStrictEnvironment(connection.environment))
      throw invalid("Only a change for production can be tested on a dump.");
    if (!isReviewable(change.state))
      throw new Failure({
        code: "CONFLICT",
        message: "This proposal has already been acted on and cannot be reviewed again.",
      });
    const dump = service.connectionOf(request.connectionId);
    if (!dumpsFor(change, connection, service.connections).includes(dump))
      throw invalid("Choose a production dump of the same project and the same kind of database.");
    const target = service.targetOf(dump);
    const open = service.proposals.find(
      (p) =>
        p.testOf?.proposalId === change.id &&
        p.target.connectionId === dump.id &&
        p.target.revision === target.revision &&
        isReviewable(p.state),
    );
    const test: Proposal = open ?? {
      ...change,
      id: service.id("prp"),
      threadId: null,
      target,
      title: `Test: ${change.title}`,
      testOf: { proposalId: change.id, snapshotAt: dump.snapshotAt ?? null },
      state: { kind: "draft" },
      createdAt: new Date().toISOString(),
    };
    if (!open) {
      service.proposals = [...service.proposals, test];
      service.emit({ kind: "proposal", proposal: test });
    }
    if (change.state.kind === "previewed") {
      const expired: Proposal = { ...change, state: { kind: "expired" } };
      service.proposals = service.proposals.map((p) => (p.id === change.id ? expired : p));
      service.emit({ kind: "proposal", proposal: expired });
    }
    return { kind: "testOnDump", proposal: test };
  },
  openReview: (service, request) => {
    const { target } = proposalOf(service, request.proposalId);
    const connection = service.connections.find((c) => c.id === target.connectionId);
    // A connection that was removed counts as one that nobody classified.
    return {
      kind: "openReview",
      window: isStrictEnvironment(connection?.environment ?? "unclassified"),
    };
  },
  listReceipts: (service, request) => ({
    kind: "listReceipts",
    receipts: service.receipts.filter((r) => r.target.projectId === request.projectId),
  }),
} satisfies Partial<Handlers>;
