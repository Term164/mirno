import {
  toServiceError,
  type MirnoClient,
  type Proposal,
  type ResultEditing,
  type ServiceError,
  type TableRef,
} from "@mirno/contracts";
import { CellEdits } from "@mirno/views";
import type { ResultSet } from "./results.svelte";

/** Editing the cells of one result: whether it may be, what was edited and the way to a proposal. */
export class CellEditing {
  readonly #result: Pick<ResultSet, "resultId" | "columns">;
  /** Whether its cells can be edited. `null` until the service was asked and answered. */
  rules = $state.raw<ResultEditing | null>(null);
  /** The table each row is one of, when it can be found there again. */
  rowsOf = $state.raw<TableRef | null>(null);
  /** Cells a person edited. They are kept nowhere else until they are proposed as a change. */
  readonly edits = new CellEdits();
  /** Why the service refused the edits. They stay, and the reason is shown with them. */
  error = $state.raw<ServiceError | null>(null);
  /** The edits are on their way to the service. */
  proposing = $state(false);
  #asked = false;

  constructor(result: Pick<ResultSet, "resultId" | "columns">) {
    this.#result = result;
  }

  /** Asks whether the cells can be edited. After a failure the next look asks again. */
  async check(client: MirnoClient): Promise<void> {
    const { resultId } = this.#result;
    if (!resultId || this.#asked) return;
    this.#asked = true;
    try {
      const { editing, rowsOf } = await client.request({ kind: "getEditing", resultId });
      this.rules = editing;
      this.rowsOf = rowsOf;
    } catch (error) {
      this.#asked = false;
      this.rules = { kind: "readOnly", reason: toServiceError(error).message };
    }
  }

  /**
   * Keeps the edited cells as a draft of one change and returns it, and lets go of them. When the
   * service refuses, the edits stay and null comes back.
   */
  async propose(client: MirnoClient): Promise<Proposal | null> {
    const { resultId, columns } = this.#result;
    if (!resultId || this.edits.count === 0 || this.proposing) return null;
    this.proposing = true;
    this.error = null;
    try {
      const sent = this.edits.list();
      const { proposal } = await client.request({
        kind: "draftEdits",
        resultId,
        edits: sent.map(({ row, col, value }) => ({
          row,
          columnId: columns[col]?.id ?? "",
          value,
        })),
      });
      this.edits.drop(sent);
      return proposal;
    } catch (error) {
      this.error = toServiceError(error);
      return null;
    } finally {
      this.proposing = false;
    }
  }

  discard(): void {
    this.edits.clear();
    this.error = null;
  }
}
