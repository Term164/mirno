import type { ConnectionId, Proposal, ProposalId, Receipt } from "@mirno/contracts";
import type { StateHost, StillWanted } from "./host";
import { ProposalTab } from "./tabs.svelte";
import { upsertById, type Workspace } from "./workspace.svelte";

/** The changes agents proposed and the receipts of those that ran, for each project. */
export class ProposalsState {
  readonly #host: Pick<StateHost, "client" | "workspace" | "workspaceOf" | "report">;

  constructor(host: Pick<StateHost, "client" | "workspace" | "workspaceOf" | "report">) {
    this.#host = host;
  }

  /** Of the project in front. */
  get list(): Proposal[] {
    return this.#host.workspace.proposals;
  }

  get receipts(): Receipt[] {
    return this.#host.workspace.receipts;
  }

  find(id: ProposalId): Proposal | null {
    return this.list.find((p) => p.id === id) ?? null;
  }

  async load(workspace: Workspace, stillWanted: StillWanted): Promise<void> {
    const { projectId } = workspace;
    if (!projectId) return;
    const { client } = this.#host;
    const [proposals, receipts] = await Promise.allSettled([
      client.request({ kind: "listProposals", projectId }),
      client.request({ kind: "listReceipts", projectId }),
    ]);
    if (!stillWanted()) return;
    if (proposals.status === "fulfilled") workspace.proposals = proposals.value.proposals;
    if (receipts.status === "fulfilled") workspace.receipts = receipts.value.receipts;
    const failed = proposals.status === "rejected" ? proposals : receipts;
    if (failed.status === "rejected") throw failed.reason;
  }

  changed(proposal: Proposal): void {
    const workspace = this.#host.workspaceOf(proposal.target.connectionId);
    if (workspace) workspace.proposals = upsertById(workspace.proposals, proposal);
  }

  receiptChanged(receipt: Receipt): void {
    const workspace = this.#host.workspaceOf(receipt.target.connectionId);
    if (workspace) workspace.receipts = upsertById(workspace.receipts, receipt);
  }

  async open(proposalId: ProposalId): Promise<void> {
    const { workspace } = this.#host;
    workspace.tabs.open(new ProposalTab(proposalId));
    if (workspace.proposals.some((p) => p.id === proposalId)) return;
    try {
      const response = await this.#host.client.request({ kind: "getProposal", proposalId });
      workspace.proposals = upsertById(workspace.proposals, response.proposal);
    } catch (error) {
      this.#host.report(error);
    }
  }

  async discard(proposalId: ProposalId): Promise<void> {
    const { workspace } = this.#host;
    try {
      const response = await this.#host.client.request({ kind: "discardProposal", proposalId });
      workspace.proposals = upsertById(workspace.proposals, response.proposal);
    } catch (error) {
      this.#host.report(error);
    }
  }

  async openReview(proposalId: ProposalId): Promise<void> {
    try {
      await this.#host.client.request({ kind: "openReview", proposalId });
    } catch (error) {
      this.#host.report(error);
    }
  }

  async copy(proposalId: ProposalId, connectionId: ConnectionId): Promise<void> {
    const { workspace } = this.#host;
    try {
      const response = await this.#host.client.request({
        kind: "copyProposal",
        proposalId,
        connectionId,
      });
      workspace.proposals = upsertById(workspace.proposals, response.proposal);
      await this.open(response.proposal.id);
    } catch (error) {
      this.#host.report(error);
    }
  }
}
