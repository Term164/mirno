import type { Proposal } from "@mirno/contracts";
import { Failure } from "../failure";
import type { MemoryService } from "../../memory-transport";
import type { Handlers } from "./types";

const missing = () => new Failure({ code: "NOT_FOUND", message: "That proposal does not exist." });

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
      target: service.targetOf(connection),
      state: { kind: "draft" },
      createdAt: new Date().toISOString(),
    };
    service.proposals = [...service.proposals, copy];
    return { kind: "copyProposal", proposal: copy };
  },
  openReview: (service, request) => {
    proposalOf(service, request.proposalId);
    return { kind: "openReview" };
  },
  listReceipts: (service, request) => ({
    kind: "listReceipts",
    receipts: service.receipts.filter((r) => r.target.projectId === request.projectId),
  }),
} satisfies Partial<Handlers>;
