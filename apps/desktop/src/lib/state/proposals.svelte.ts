import {
  toServiceError,
  type ConnectionId,
  type Proposal,
  type ProposalId,
  type Receipt,
  type ReceiptId,
  type ResultId,
  type ServiceError,
} from "@mirno/contracts";
import { NO_CHANGE_AT_CARET } from "../statements";
import { TAB_BLOCKED } from "../surface-page";
import { changeTitle } from "../text";
import type { StateHost, StillWanted } from "./host";
import type { ResultSet } from "./results.svelte";
import { ProposalTab, type QueryTab } from "./tabs.svelte";
import { upsertById, type Workspace } from "./workspace.svelte";

type Host = Pick<StateHost, "client" | "workspace" | "workspaceOf" | "report" | "pageOpener">;

const NOTHING_TO_PROPOSE: ServiceError = { code: "INVALID_REQUEST", message: NO_CHANGE_AT_CARET };

/**
 * The proposed changes and the receipts of those that ran, for each project. Nothing here
 * approves a change: the review window shows it, and a system dialog approves it.
 */
export class ProposalsState {
  readonly #host: Host;
  /** The receipt an action is running for, so its buttons wait. */
  working = $state<ReceiptId | null>(null);
  /** A test is being drafted, so a second click does not start another. */
  drafting = $state(false);
  /** Results the service answered for or is asked about, so none is asked about twice. */
  readonly #asked = new WeakSet<ResultSet>();

  constructor(host: Host) {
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
      return;
    }
    if (!this.#host.pageOpener("review", { proposalId })) this.#host.report(TAB_BLOCKED);
  }

  async copy(proposalId: ProposalId, connectionId: ConnectionId): Promise<void> {
    await this.#show(async (client) =>
      client.request({ kind: "copyProposal", proposalId, connectionId }),
    );
  }

  /** Drafts the change for a production dump and shows its review. Production is not touched. */
  async testOnDump(proposalId: ProposalId, connectionId: ConnectionId): Promise<void> {
    if (this.drafting) return;
    this.drafting = true;
    try {
      const { client } = this.#host;
      const { proposal } = await client.request({ kind: "testOnDump", proposalId, connectionId });
      this.#open(proposal);
      await this.openReview(proposal.id);
    } catch (error) {
      this.#host.report(error);
    } finally {
      this.drafting = false;
    }
  }

  /** Keeps the statement at the caret as a draft, from the text as it is now. Nothing runs. */
  async propose(tab: Pick<QueryTab, "connectionId" | "currentWrite">): Promise<void> {
    const { connectionId } = tab;
    await this.#show(async (client) => {
      const sql = await tab.currentWrite();
      if (sql === null) throw NOTHING_TO_PROPOSE;
      return client.request({ kind: "draftChange", connectionId, title: changeTitle(sql), sql });
    });
  }

  /** Asks whether the cells of a result can be edited. After a failure the next look asks again. */
  async checkEditing(result: ResultSet): Promise<void> {
    const { resultId } = result;
    if (!resultId || this.#asked.has(result)) return;
    this.#asked.add(result);
    try {
      result.editing = (await this.#host.client.request({ kind: "getEditing", resultId })).editing;
    } catch (error) {
      this.#asked.delete(result);
      result.editing = { kind: "readOnly", reason: toServiceError(error).message };
    }
  }

  /**
   * Keeps the edited cells of a result as a draft of one change and shows it. When the service
   * refuses, the edits stay and the reason is shown with them.
   */
  async proposeEdits(result: ResultSet): Promise<void> {
    const { resultId, edits } = result;
    if (!resultId || edits.count === 0 || result.proposing) return;
    result.proposing = true;
    result.editError = null;
    try {
      const proposal = await this.#draftEdits(resultId, result);
      this.#open(proposal);
    } catch (error) {
      result.editError = toServiceError(error);
    } finally {
      result.proposing = false;
    }
  }

  async #draftEdits(resultId: ResultId, result: ResultSet): Promise<Proposal> {
    const sent = result.edits.list();
    const { proposal } = await this.#host.client.request({
      kind: "draftEdits",
      resultId,
      edits: sent.map(({ row, col, value }) => ({
        row,
        columnId: result.columns[col]?.id ?? "",
        value,
      })),
    });
    result.edits.drop(sent);
    return proposal;
  }

  /** Drafts the way back from a receipt and shows it. It needs its own review. */
  async revert(receiptId: ReceiptId): Promise<void> {
    await this.#onReceipt(receiptId, async () => {
      const { client } = this.#host;
      const { proposal } = await client.request({ kind: "revertReceipt", receiptId });
      this.#open(proposal);
    });
  }

  async checkOutcome(receiptId: ReceiptId): Promise<void> {
    await this.#onReceipt(receiptId, async () => {
      const { client } = this.#host;
      this.receiptChanged((await client.request({ kind: "checkOutcome", receiptId })).receipt);
    });
  }

  /** Asks for a system dialog. Only a yes there decides what an unknown outcome was. */
  async settle(receiptId: ReceiptId, saved: boolean): Promise<void> {
    await this.#onReceipt(receiptId, async () => {
      const { client } = this.#host;
      const { receipt } = await client.request({ kind: "settleOutcome", receiptId, saved });
      this.receiptChanged(receipt);
    });
  }

  /** Asks for a system dialog. Only a yes there deletes the old and new values. */
  async forget(receiptId: ReceiptId): Promise<void> {
    await this.#onReceipt(receiptId, async () => {
      const { client } = this.#host;
      this.receiptChanged((await client.request({ kind: "forgetRecovery", receiptId })).receipt);
    });
  }

  async #onReceipt(receiptId: ReceiptId, work: () => Promise<void>): Promise<void> {
    if (this.working) return;
    this.working = receiptId;
    try {
      await work();
    } catch (error) {
      this.#host.report(error);
    } finally {
      this.working = null;
    }
  }

  async #show(make: (client: StateHost["client"]) => Promise<{ proposal: Proposal }>) {
    try {
      this.#open((await make(this.#host.client)).proposal);
    } catch (error) {
      this.#host.report(error);
    }
  }

  /** In its own project, also when the person went to another one meanwhile. */
  #open(proposal: Proposal): void {
    this.changed(proposal);
    const home = this.#host.workspaceOf(proposal.target.connectionId);
    home?.tabs.open(new ProposalTab(proposal.id));
  }
}
