import type { CheckReport, ServiceError } from "@mirno/contracts";

/** The last check of the connection and what the person decided about it. */
export class CheckSession {
  checking = $state(false);
  report = $state.raw<CheckReport | null>(null);
  #key = $state.raw<string | null>(null);
  error = $state.raw<ServiceError | null>(null);
  /** The decision about another database answering. Nothing is chosen until the person chooses. */
  differentChoice = $state<"use" | "decline" | null>(null);
  keyChangeConfirmed = $state(false);

  /** The report, when it was made for exactly the form that has `formKey` now. */
  fresh(formKey: string): CheckReport | null {
    return this.report !== null && this.#key === formKey ? this.report : null;
  }

  /** Keeps a report with the form it is about, and starts the decisions over. */
  record(report: CheckReport, formKey: string): void {
    this.report = report;
    this.#key = formKey;
    this.differentChoice = null;
    this.keyChangeConfirmed = false;
  }

  /** The report still holds, now that the form has another key. */
  rekey(formKey: string | null): void {
    this.#key = formKey;
  }

  /** Whether the report was made for the form with this key. */
  isFor(formKey: string): boolean {
    return this.#key === formKey;
  }

  /** Forgets the report. */
  clear(): void {
    this.report = null;
    this.#key = null;
  }
}
