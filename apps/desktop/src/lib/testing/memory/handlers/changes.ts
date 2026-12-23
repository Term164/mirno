import type { Proposal, Receipt } from "@mirno/contracts";
import { analyze } from "../analyze";
import { changeOf, editingOf } from "../edits";
import { Failure, notFound, sleep } from "../failure";
import type { MemoryService } from "../../memory-transport";
import type { Handlers } from "./types";

const conflict = (message: string) => new Failure({ code: "CONFLICT", message });

function receiptOf(service: MemoryService, id: string): Receipt {
  const found = service.receipts.find((r) => r.id === id);
  if (!found) throw notFound("receipt");
  return found;
}

function unknownReceipt(service: MemoryService, id: string): Receipt {
  const found = receiptOf(service, id);
  if (found.state !== "unknown") throw conflict("The outcome of this change is known already.");
  return found;
}

function keep(service: MemoryService, receipt: Receipt): Receipt {
  service.receipts = service.receipts.map((r) => (r.id === receipt.id ? receipt : r));
  service.emit({ kind: "receipt", receipt });
  return receipt;
}

function add(service: MemoryService, proposal: Proposal): Proposal {
  service.proposals = [...service.proposals, proposal];
  service.emit({ kind: "proposal", proposal });
  return proposal;
}

/** What the person does in the system dialog. */
async function confirmed(service: MemoryService, message: string): Promise<void> {
  const { confirmDelayMs, confirmChoice } = service.options;
  if (confirmDelayMs > 0) await sleep(confirmDelayMs);
  if (confirmChoice === "cancel") throw new Failure({ code: "PERMISSION_DENIED", message });
}

export const changeHandlers = {
  draftChange: (service, request) => {
    const connection = service.connectionOf(request.connectionId);
    if (request.title.trim() === "")
      throw new Failure({ code: "INVALID_REQUEST", message: "Give the change a name." });
    if (analyze(request.sql).some((span) => span.classification.kind === "read"))
      throw new Failure({
        code: "INVALID_REQUEST",
        message: "That statement only reads data. Run it in a query.",
      });
    const proposal = add(service, {
      id: service.id("prp"),
      threadId: null,
      actor: { kind: "person" },
      target: service.targetOf(connection),
      title: request.title.trim(),
      intent: "",
      proposedSql: request.sql,
      reverts: null,
      state: { kind: "draft" },
      createdAt: new Date().toISOString(),
    });
    return { kind: "draftChange", proposal };
  },
  getEditing: (service, request) => ({
    kind: "getEditing",
    editing: editingOf(service, request.resultId),
  }),
  draftEdits: (service, request) => {
    const { connection, title, intent, sql } = changeOf(service, request.resultId, request.edits);
    const proposal = add(service, {
      id: service.id("prp"),
      threadId: null,
      actor: { kind: "person" },
      target: service.targetOf(connection),
      title,
      intent,
      proposedSql: sql,
      reverts: null,
      state: { kind: "draft" },
      createdAt: new Date().toISOString(),
    });
    return { kind: "draftEdits", proposal };
  },
  revertReceipt: (service, request) => {
    const receipt = receiptOf(service, request.receiptId);
    if (receipt.state !== "committed")
      throw conflict("Only a change that was saved can be reverted.");
    if (receipt.recovery.kind === "none") throw conflict(receipt.recovery.reason);
    const source = service.proposals.find((p) => p.id === receipt.proposalId);
    const proposal = add(service, {
      id: service.id("prp"),
      threadId: null,
      actor: { kind: "person" },
      target: receipt.target,
      title: `Revert: ${receipt.title}`,
      intent: `Put back the old values of “${receipt.title}”.`,
      proposedSql: source?.proposedSql ?? "",
      reverts: receipt.id,
      state: { kind: "draft" },
      createdAt: new Date().toISOString(),
    });
    return { kind: "revertReceipt", proposal };
  },
  checkOutcome: (service, request) => {
    const receipt = unknownReceipt(service, request.receiptId);
    const evidence = {
      checkedAt: new Date().toISOString(),
      newValues: receipt.rows,
      oldValues: 0,
      other: 0,
    };
    return { kind: "checkOutcome", receipt: keep(service, { ...receipt, evidence }) };
  },
  settleOutcome: async (service, request) => {
    const receipt = unknownReceipt(service, request.receiptId);
    await confirmed(service, "This was not confirmed. The outcome stays unknown.");
    const settled: Receipt = {
      ...receipt,
      state: request.saved ? "committed" : "notCommitted",
      evidence: null,
    };
    return { kind: "settleOutcome", receipt: keep(service, settled) };
  },
  forgetRecovery: async (service, request) => {
    const receipt = receiptOf(service, request.receiptId);
    if (receipt.recovery.kind === "none") throw conflict(receipt.recovery.reason);
    await confirmed(service, "This was not confirmed. Nothing was deleted.");
    const recovery = { kind: "none" as const, reason: "A person deleted the old values." };
    const next = keep(service, { ...receipt, recovery, recoveryExpiresAt: null });
    return { kind: "forgetRecovery", receipt: next };
  },
} satisfies Partial<Handlers>;
