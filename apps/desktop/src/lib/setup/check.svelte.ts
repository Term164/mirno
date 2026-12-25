import type { CheckReport, FoundTable, ServiceError } from "@mirno/contracts";

/** What a report is about, from everything the form holds to the bare address. */
export interface CheckKeys {
  form: string;
  /** The address, the accounts and their secrets. */
  connection: string;
  endpoint: string;
}

/** The last check of the connection and what the person decided about it. */
export class CheckSession {
  checking = $state(false);
  report = $state.raw<CheckReport | null>(null);
  #keys = $state.raw<CheckKeys | null>(null);
  /** The tables a check read last. They outlive a report that no longer fits the form. */
  #tables = $state.raw<{ endpoint: string; tables: FoundTable[] } | null>(null);
  error = $state.raw<ServiceError | null>(null);
  /** The decision about another database answering. Nothing is chosen until the person chooses. */
  differentChoice = $state<"use" | "decline" | null>(null);
  keyChangeConfirmed = $state(false);

  /** The report, when it was made for exactly the form that has `formKey` now. */
  fresh(formKey: string): CheckReport | null {
    return this.report !== null && this.#keys?.form === formKey ? this.report : null;
  }

  /** The report, when it was made with the same address, accounts and secrets. */
  forConnection(connectionKey: string): CheckReport | null {
    return this.#keys?.connection === connectionKey ? this.report : null;
  }

  /** The tables of the database at this address, when a check read them. */
  tablesOf(endpointKey: string): FoundTable[] | null {
    return this.#tables?.endpoint === endpointKey ? this.#tables.tables : null;
  }

  /** Keeps a report with the form it is about, and starts the decisions over. */
  record(report: CheckReport, keys: CheckKeys): void {
    this.report = report;
    this.#keys = keys;
    if (report.tables) this.#tables = { endpoint: keys.endpoint, tables: report.tables };
    this.differentChoice = null;
    this.keyChangeConfirmed = false;
  }

  /** The report still holds, now that the form has other keys. */
  rekey(keys: CheckKeys | null): void {
    this.#keys = keys;
  }

  /** Whether the report was made for the form with this key. */
  isFor(formKey: string): boolean {
    return this.#keys?.form === formKey;
  }

  /** Forgets the report. */
  clear(): void {
    this.report = null;
    this.#keys = null;
  }
}
