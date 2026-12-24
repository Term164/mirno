import {
  toServiceError,
  type Connection,
  type MirnoClient,
  type NewRowColumn,
  type Proposal,
  type ResultId,
  type ServiceError,
} from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import { changesOff } from "../rules/proposal-state";
import type { QueryTab } from "./tabs.svelte";

/** The row a person writes for the table in front. It is kept nowhere else until it is proposed. */
export class NewRow {
  /** The form is shown. */
  open = $state(false);
  /** By column. No value is NULL, and a column that is not in here is left to the database. */
  readonly values = new SvelteMap<string, string | null>();
  /** Why the service refused the row. What was typed stays. */
  error = $state.raw<ServiceError | null>(null);
  /** The row is on its way to the service. */
  proposing = $state(false);

  /** Sets a column. `undefined` leaves it to the database again. */
  set(column: string, value: string | null | undefined): void {
    if (value === undefined) this.values.delete(column);
    else this.values.set(column, value);
  }

  /** Keeps the row as a draft of a change and returns it, or null when the service refuses it. */
  async propose(client: MirnoClient, resultId: ResultId): Promise<Proposal | null> {
    if (this.proposing) return null;
    this.proposing = true;
    this.error = null;
    try {
      const values = [...this.values].map(([column, value]) => ({ column, value }));
      const { proposal } = await client.request({ kind: "draftNewRow", resultId, values });
      this.discard();
      return proposal;
    } catch (error) {
      this.error = toServiceError(error);
      return null;
    } finally {
      this.proposing = false;
    }
  }

  discard(): void {
    this.values.clear();
    this.error = null;
    this.open = false;
  }
}

/** The columns a new row can have, or null where no row can be added to what is in front. */
export function newRowColumns(
  tab: QueryTab,
  connection: Connection | null,
): readonly NewRowColumn[] | null {
  const result = tab.activeResult;
  if (!connection || tab.view !== "table" || result?.status !== "ready") return null;
  const { rules } = result.cells;
  if (rules?.kind !== "editable" || rules.rows.kind !== "allowed") return null;
  return changesOff(connection) === null ? rules.rows.columns : null;
}

/** What becomes of a column that is left empty. */
export function leftOut(column: NewRowColumn): string {
  if (column.columnType === "bytes") return "Cannot be typed here";
  if (column.hasDefault) return "Filled in";
  return column.nullable ? "NULL" : "Required";
}
