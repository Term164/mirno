import type { CheckReport, CheckStepKind, SetupLimits } from "@mirno/contracts";
import { FocusSignal } from "../focus.svelte";
import type { CheckSession } from "./check.svelte";
import type { HiddenColumns } from "./columns.svelte";
import type { DatabasePicker } from "./databases.svelte";
import type { FieldProblems } from "./fields.svelte";
import { suggestedName, usesChangePassword, type FormValues } from "./form";
import type { ProjectEditor } from "./projects.svelte";

/** The questions a new connection is made with, in order. */
export const SETUP_STEPS = ["connect", "purpose", "agents"] as const;
export type SetupStep = (typeof SETUP_STEPS)[number];

/** Where a field is asked for. Everything that is not here belongs to connecting. */
const STEP_OF: Record<string, SetupStep> = {
  environment: "purpose",
  name: "purpose",
  project: "purpose",
  projectName: "purpose",
  restricted: "agents",
};

function indexOf(field: string): number {
  return SETUP_STEPS.indexOf(STEP_OF[field] ?? "connect");
}

/** What the steps need of the window around them. */
export interface WizardHost {
  readonly values: FormValues;
  readonly limits: SetupLimits;
  readonly fields: FieldProblems;
  readonly checkSession: CheckSession;
  readonly columns: HiddenColumns;
  readonly databases: DatabasePicker;
  readonly projectEditor: ProjectEditor;
  readonly pins: { readonly key: string };
  readonly formKey: string;
  readonly focusResults: FocusSignal;
  /** The report about the connection as it is now, or null. */
  readonly connectionReport: CheckReport | null;
  readonly busy: boolean;
  /** Shows the problems of the steps so far. Returns whether there are none. */
  validate(): boolean;
  check(options?: { quietly?: boolean }): Promise<void>;
  save(): Promise<void>;
}

/**
 * Whether a finished check has something to say about connecting that is worth stopping for.
 * `seen` is a check whose words the person has read already.
 */
function warns(report: CheckReport, seen: CheckReport | null = null): boolean {
  // What an account may do is asked for later, once it is known what the database is.
  const later: CheckStepKind[] = ["changeAccount", "agentAccess"];
  return report.steps.some(
    ({ step, status, message }) =>
      !later.includes(step) &&
      status !== "passed" &&
      status !== "skipped" &&
      !seen?.steps.some((s) => s.step === step && s.status === status && s.message === message),
  );
}

/** Leads through a new connection: reach it, say what it is, decide what agents may do there. */
export class SetupWizard {
  readonly #host: WizardHost;
  step = $state<SetupStep>("connect");
  /** The step stays to show what a check found. */
  holding = $state(false);
  /** The person asked to try the connection, not to go on. It lasts until they go on. */
  testing = $state(false);
  /** What the check was about that the step stayed for. */
  #heldFor: string | null = null;
  /** The name the window filled in. It follows the database until the person types one. */
  #suggested = "";
  /** Moves focus to the question of a step that just appeared. */
  readonly focusStep = new FocusSignal();
  /** Moves focus to the list of databases. */
  readonly focusPicker = new FocusSignal();

  constructor(host: WizardHost) {
    this.#host = host;
  }

  get number(): number {
    return SETUP_STEPS.indexOf(this.step) + 1;
  }

  /** Whether the person has come to this field, so it can be asked for. */
  hasReached(field: string): boolean {
    return indexOf(field) < this.number;
  }

  /** Shows the step of the first of these fields. */
  reveal(fields: readonly string[]): void {
    const first = Math.min(...fields.map(indexOf));
    const step = SETUP_STEPS[first];
    if (step && step !== this.step) this.#show(step);
  }

  /** A check that failed does not have to hold up a connection, for example to a server that is off. */
  get skipOffered(): boolean {
    const { checkSession, connectionReport, values, pins } = this.#host;
    if (this.step !== "connect" || !this.holding) return false;
    if (values.engine !== "sqlite" && values.ssh && pins.key === "") return false;
    return checkSession.error !== null || connectionReport?.outcome === "failed";
  }

  /** Tries the connection and stays, so the person sees whether it works. */
  async test(): Promise<void> {
    const host = this.#host;
    if (host.busy || this.step !== "connect") return;
    this.#suggestName();
    if (!host.validate()) return;
    this.testing = true;
    // Good news stands beside the button. Only trouble has a place to go to.
    await host.check({ quietly: true });
    if (this.connectedWell) this.holding = false;
    else this.#hold();
    // Without a name one of several has to be chosen, and the list may be out of sight.
    if (this.#needsPick && this.#severalListed) this.focusPicker.request();
    else if (this.holding && host.connectionReport) host.focusResults.request();
  }

  /** Goes on with what was asked for before Mirno had a question of its own. */
  resume(): Promise<void> {
    return this.testing ? this.test() : this.next();
  }

  async next(): Promise<void> {
    if (this.#host.busy) return;
    this.testing = false;
    switch (this.step) {
      case "connect":
        return this.#connect();
      case "purpose":
        return this.#decidePurpose();
      case "agents":
        return this.#host.save();
    }
  }

  /** Goes on without a working connection. */
  skip(): void {
    if (!this.skipOffered) return;
    this.#suggestName();
    if (this.#needsPick) {
      this.#host.fields.fail("database", {
        message: "Enter the name of the database to go on without connecting.",
      });
      return;
    }
    if (this.#host.validate()) this.#goTo("purpose");
  }

  back(): void {
    const before = SETUP_STEPS[this.number - 2];
    if (before && !this.#host.busy) this.#goTo(before);
  }

  async #connect(): Promise<void> {
    const host = this.#host;
    this.#suggestName();
    if (!host.validate()) return;
    if (this.#needsPick && !(await this.#pickDatabase())) return;
    this.#suggestName();
    if (host.connectionReport?.outcome !== "connected") {
      // What was said about the way to the server when it was listed holds for each database.
      const seen = host.databases.report;
      await host.check();
      const report = host.connectionReport;
      if (report?.outcome !== "connected" || warns(report, seen)) return this.#hold();
    }
    this.#goTo("purpose");
  }

  /** A PostgreSQL server without the name of a database, which Mirno lists to choose from. */
  get #needsPick(): boolean {
    const { values } = this.#host;
    return values.engine === "postgres" && values.database.trim() === "";
  }

  get #severalListed(): boolean {
    return (this.#host.databases.names?.length ?? 0) > 1;
  }

  /** Lists the databases, or takes the ones that were picked. False while there is no pick. */
  async #pickDatabase(): Promise<boolean> {
    const host = this.#host;
    const asked = host.databases.names !== null;
    if (!asked) {
      await host.check({ quietly: true });
      if (host.databases.names === null) {
        this.#hold();
        if (host.connectionReport) host.focusResults.request();
        return false;
      }
      // A server with one database leaves nothing to choose.
      if (this.#severalListed) {
        this.#hold();
        this.focusPicker.request();
        return false;
      }
    }
    if (host.databases.use()) return true;
    this.focusPicker.request();
    return false;
  }

  async #decidePurpose(): Promise<void> {
    const host = this.#host;
    const { projectEditor } = host;
    if (projectEditor.form) {
      await projectEditor.submit();
      if (projectEditor.form) return;
    }
    if (!host.validate()) return;
    // What the account for changes has to be allowed depends on the answer just given.
    if (
      usesChangePassword(host.values) &&
      host.connectionReport?.outcome === "connected" &&
      this.#heldFor !== host.formKey
    ) {
      await host.check();
      const step = host.connectionReport?.steps.find((s) => s.step === "changeAccount");
      if (step?.status !== "passed") return this.#hold();
    }
    this.#goTo("agents");
  }

  /** Mirno connected with what is in the form, and found nothing to warn about. */
  get connectedWell(): boolean {
    const report = this.#host.connectionReport;
    return report?.outcome === "connected" && !warns(report);
  }

  #hold(): void {
    this.holding = true;
    this.#heldFor = this.#host.formKey;
  }

  #suggestName(): void {
    const { values, limits } = this.#host;
    if (values.name.trim() !== "" && values.name !== this.#suggested) return;
    this.#suggested = suggestedName(values, limits, this.#host.databases.several);
    values.name = this.#suggested;
  }

  #show(step: SetupStep): void {
    this.step = step;
    this.holding = false;
    this.#heldFor = null;
    this.#host.fields.attempted = false;
    this.#host.columns.close();
  }

  #goTo(step: SetupStep): void {
    this.#show(step);
    if (step === "agents") this.#host.columns.suggest();
    this.focusStep.request();
  }
}
