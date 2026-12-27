import {
  type ConnectionId,
  type Proposal,
  type ProposalId,
  type Receipt,
  type ReceiptId,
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
 * approves a change: a system dialog does, for production after a window of its own.
 */
export class ProposalsState {
  readonly #host: Host;
  /** The receipt an action is running for, so its buttons wait. */
  working = $state<ReceiptId | null>(null);
  /** A test or a deletion is being drafted, so a second click does not start another. */
  drafting = $state(false);
  /** The change whose review was asked for and has not opened, or waits for the system dialog. */
  reviewing = $state<ProposalId | null>(null);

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
    const { arrivals } = workspace;
    const [proposals, receipts] = await Promise.allSettled([
      arrivals.proposals.fetch(
        async () => (await client.request({ kind: "listProposals", projectId })).proposals,
      ),
      arrivals.receipts.fetch(
        async () => (await client.request({ kind: "listReceipts", projectId })).receipts,
      ),
    ]);
    if (!stillWanted()) return;
    if (proposals.status === "fulfilled") workspace.proposals = proposals.value;
    if (receipts.status === "fulfilled") workspace.receipts = receipts.value;
    const failed = proposals.status === "rejected" ? proposals : receipts;
    if (failed.status === "rejected") throw failed.reason;
  }

  changed(proposal: Proposal): void {
    const workspace = this.#host.workspaceOf(proposal.target.connectionId);
    if (workspace) this.#put(workspace, proposal);
  }

  receiptChanged(receipt: Receipt): void {
    const workspace = this.#host.workspaceOf(receipt.target.connectionId);
    if (!workspace) return;
    workspace.receipts = upsertById(workspace.receipts, receipt);
    workspace.arrivals.receipts.arrived(receipt);
  }

  /** Takes in a proposal, also when a list that is being fetched has an older one. */
  #put(workspace: Workspace, proposal: Proposal): void {
    workspace.proposals = upsertById(workspace.proposals, proposal);
    workspace.arrivals.proposals.arrived(proposal);
  }

  async open(proposalId: ProposalId): Promise<void> {
    const { workspace } = this.#host;
    workspace.tabs.open(new ProposalTab(proposalId));
    if (workspace.proposals.some((p) => p.id === proposalId)) return;
    try {
      const response = await this.#host.client.request({ kind: "getProposal", proposalId });
      this.#put(workspace, response.proposal);
    } catch (error) {
      this.#host.report(error);
    }
  }

  async discard(proposalId: ProposalId): Promise<void> {
    const { workspace } = this.#host;
    try {
      const response = await this.#host.client.request({ kind: "discardProposal", proposalId });
      this.#put(workspace, response.proposal);
    } catch (error) {
      this.#host.report(error);
    }
  }

  /**
   * Production is reviewed in a window of its own. Elsewhere the service reads the rows and a system
   * dialog asks at once, so this can wait for as long as a person looks at it.
   */
  async openReview(proposalId: ProposalId): Promise<void> {
    if (this.reviewing) return;
    this.reviewing = proposalId;
    try {
      const { window } = await this.#host.client.request({ kind: "openReview", proposalId });
      if (window && !this.#host.pageOpener("review", { proposalId }))
        this.#host.report(TAB_BLOCKED);
    } catch (error) {
      this.#host.report(error);
    } finally {
      this.reviewing = null;
    }
  }

  async copy(proposalId: ProposalId, connectionId: ConnectionId): Promise<void> {
    try {
      const { client } = this.#host;
      this.#open(
        (await client.request({ kind: "copyProposal", proposalId, connectionId })).proposal,
      );
    } catch (error) {
      this.#host.report(error);
    }
  }

  /** Drafts the change for a production dump and shows its review. Production is not touched. */
  async testOnDump(proposalId: ProposalId, connectionId: ConnectionId): Promise<void> {
    if (this.drafting) return;
    this.drafting = true;
    try {
      const { client } = this.#host;
      await this.#review(
        (await client.request({ kind: "testOnDump", proposalId, connectionId })).proposal,
      );
    } catch (error) {
      this.#host.report(error);
    } finally {
      this.drafting = false;
    }
  }

  /** Keeps the statement at the caret, from the text as it is now, as a change and shows its review. */
  async propose(tab: Pick<QueryTab, "connectionId" | "currentWrite">): Promise<void> {
    const { connectionId } = tab;
    try {
      const sql = await tab.currentWrite();
      if (sql === null) throw NOTHING_TO_PROPOSE;
      const title = changeTitle(sql);
      const { client } = this.#host;
      await this.#review(
        (await client.request({ kind: "draftChange", connectionId, title, sql })).proposal,
      );
    } catch (error) {
      this.#host.report(error);
    }
  }

  /** Shows the review of the edited cells of a result as one change. The reason a refusal gives stays with them. */
  async proposeEdits(result: ResultSet): Promise<void> {
    const proposal = await result.cells.propose(this.#host.client);
    if (proposal) await this.#review(proposal);
  }

  /** Shows the review of the row written for the table in front. A refusal is said beside its fields. */
  async proposeRow(tab: Pick<QueryTab, "activeResult" | "newRow">): Promise<void> {
    const resultId = tab.activeResult?.resultId;
    if (!resultId) return;
    const proposal = await tab.newRow.propose(this.#host.client, resultId);
    if (proposal) await this.#review(proposal);
  }

  /** Shows the review of deleting these rows of a result. They stay until it is approved. */
  async proposeDeletion(
    { resultId }: Pick<ResultSet, "resultId">,
    rows: readonly number[],
  ): Promise<void> {
    if (!resultId || this.drafting) return;
    this.drafting = true;
    try {
      const { client } = this.#host;
      const { proposal } = await client.request({
        kind: "draftDeletion",
        resultId,
        rows: [...rows],
      });
      await this.#review(proposal);
    } catch (error) {
      this.#host.report(error);
    } finally {
      this.drafting = false;
    }
  }

  /** Drafts the way back from a receipt and shows its review. */
  async revert(receiptId: ReceiptId): Promise<void> {
    await this.#onReceipt(receiptId, async () => {
      const { client } = this.#host;
      await this.#review((await client.request({ kind: "revertReceipt", receiptId })).proposal);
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

  /**
   * A person asked for this change just now, so its review opens at once. The tab behind it keeps
   * the change when the review is closed, and shows the receipt.
   */
  async #review(proposal: Proposal): Promise<void> {
    this.#open(proposal);
    await this.openReview(proposal.id);
  }

  /** In its own project, also when the person went to another one meanwhile. */
  #open(proposal: Proposal): void {
    this.changed(proposal);
    const home = this.#host.workspaceOf(proposal.target.connectionId);
    home?.tabs.open(new ProposalTab(proposal.id));
  }
}
