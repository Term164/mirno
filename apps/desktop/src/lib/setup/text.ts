import {
  defaults,
  unknownKind,
  type CheckReport,
  type Connection,
  type CreatedAccounts,
  type CheckStepKind,
  type Dialect,
  type IdentityFinding,
  type SameServer,
  type SecretState,
  type StepStatus,
} from "@mirno/contracts";
import { counted, inert } from "@mirno/views/plain";
import type { AddedNotice } from "./state.svelte";
import { secretName, type SecretKind } from "./secret-input";

const STEP_LABELS: Record<CheckStepKind, string> = {
  file: "SQLite file",
  transport: "Encryption rule",
  sshHostKey: "SSH host key",
  ssh: "SSH tunnel",
  tls: "Certificate",
  login: "Login",
  database: "Database",
  connect: "Connection",
  catalog: "Table definitions",
  identity: "Database identity",
  agentAccess: "Agent access",
  changeAccount: "Account for changes",
};

export function stepLabel(step: CheckStepKind): string {
  return STEP_LABELS[step];
}

/** The administrator a server usually comes with. A file has none. */
const ADMINISTRATORS: Record<Dialect, string | null> = {
  sqlite: null,
  postgres: "postgres",
  mysql: "root",
};

/** What to do when the login that was typed cannot create accounts. */
export function signInText(engine: Dialect): string {
  const usual = ADMINISTRATORS[engine];
  const example = usual ? `, such as ${usual}` : "";
  return `Mirno creates one when you sign in with a login that may create accounts${example}. That login is used once and is not kept.`;
}

/** What a save made on the server, in one sentence each. */
export function createdAccountsText({ reader, change, changeRefused }: CreatedAccounts): string {
  const made = change
    ? `Mirno created ${reader} for reading and ${change} for changes.`
    : `Mirno created ${reader} for reading.`;
  return changeRefused ? `${made} It created no account for changes. ${changeRefused}` : made;
}

/** Names in a sentence. Of many, the first few and how many there are besides. */
export function namesText(names: readonly string[]): string {
  const most = defaults.setup.databasesNamedMax;
  const list = new Intl.ListFormat("en");
  const shown = names.map((name) => inert(name));
  // One more takes no more room than to say that there is one more.
  if (names.length <= most + 1) return list.format(shown);
  return list.format([...shown.slice(0, most), `${names.length - most} more`]);
}

/** Which databases were added, and what is in the way of the rest. */
export function addedText({ connections, failed }: AddedNotice): string {
  const names = namesText(connections.map(({ name }) => name));
  if (!failed) return names;
  return `${names}. ${failed.database} could not be added. ${failed.error.message} Add the rest with Edit connection.`;
}

/** What the button says that goes on with a connection in the main window. */
export function openLabel({ name }: Connection): string {
  return `Open ${inert(name)}`;
}

/** What became of the other databases of the server after a save. */
export function sameServerText({ changed, failed }: SameServer): string {
  const parts = [];
  if (changed.length > 0) parts.push(`${namesText(changed)} got the same address and login.`);
  if (failed.length > 0)
    parts.push(
      `${namesText(failed)} could not be changed and still ${failed.length === 1 ? "has" : "have"} the old ones. Edit ${failed.length === 1 ? "it" : "them"} to change that.`,
    );
  return parts.join(" ");
}

const STATUS_LABELS: Record<StepStatus, string> = {
  passed: "Passed",
  warning: "Warning",
  failed: "Failed",
  needsConfirmation: "Needs your decision",
  skipped: "Skipped",
};

export function statusLabel(status: StepStatus): string {
  return STATUS_LABELS[status];
}

/** Says whether a secret is held. It never has a value to show. */
export function secretStateText(kind: SecretKind, state: SecretState): string {
  const name = secretName(kind);
  switch (state) {
    case "notSet":
      return `No ${name} is saved.`;
    case "stored":
      return `A ${name} is saved in your system's credential store.`;
    case "sessionOnly":
      return `A ${name} is held in memory until Mirno quits.`;
    case "missing":
      return `No ${name} is held for this server, user and route. ${
        kind === "changePassword" ? "Changes are off" : "This connection cannot log in"
      } until you enter it again.`;
    case "unavailable":
      return `Mirno could not read the credential store, for example because it is locked. The ${name} may be fine. Unlock the store and try again.`;
    default:
      return unknownKind(state, `Mirno cannot tell whether a ${name} is saved.`, "secret state");
  }
}

export function identityText(finding: IdentityFinding): string | null {
  switch (finding) {
    case "notChecked":
      return null;
    case "willBeLearned":
      return "Mirno has not seen this database before. It will remember which database answers here and tell you if another one does.";
    case "same":
      return "This is the database Mirno knew for this connection.";
    case "different":
      return "Another database answers at this address. It is not the one Mirno knew for this connection.";
    case "replaced":
      return "A new copy has taken the place of the database Mirno knew. Mirno uses it, as you chose.";
    default:
      return unknownKind(finding, null, "identity finding");
  }
}

/** The catalog step says whether the tables were read. Nothing else decides it. */
function catalogStep(report: CheckReport) {
  return report.steps.find((step) => step.step === "catalog") ?? null;
}

function tablesRead(report: CheckReport): boolean {
  return catalogStep(report)?.status === "passed";
}

/** What a finished check says to a screen reader. For a connection it adds what happened to the tables. */
export function checkSummary(report: CheckReport): string {
  switch (report.outcome) {
    case "connected": {
      const catalog = catalogStep(report);
      if (!catalog && report.databases)
        return `Connected. This login can open ${counted(report.databases.length, "database", "databases")}.`;
      return catalog ? `Connected. ${catalog.message}` : "Connected.";
    }
    case "needsHostKey":
      return "The test stopped. Compare the SSH host key before going on.";
    case "failed":
      return "The test failed. The steps show where it stopped.";
    default:
      return unknownKind(
        report.outcome,
        "The test ended. The steps show what happened.",
        "check outcome",
      );
  }
}

/** The heading of a check result. */
export function checkTitle(report: CheckReport): string {
  switch (report.outcome) {
    case "connected":
      return tablesRead(report) || (report.databases && !catalogStep(report))
        ? "Connected"
        : "Connected, but the tables were not read";
    case "needsHostKey":
      return "Stopped before login";
    case "failed":
      return "The test failed";
    default:
      return unknownKind(report.outcome, "The test ended", "check outcome");
  }
}

/**
 * Whether exactly the settings in the form were checked: the address, account, encryption, SSH
 * route, restricted columns and environment. A name does not change what a check finds.
 * `fresh` is the report for these settings, and `hadReport` says an earlier one exists for others.
 */
export function checkedNote(fresh: CheckReport | null, hadReport: boolean): string {
  if (!fresh) {
    return hadReport
      ? "You changed the settings after the last test. These settings have not been tested."
      : "These settings have not been tested.";
  }
  switch (fresh.outcome) {
    case "connected":
      return "These settings were tested. Mirno connected.";
    case "needsHostKey":
      return "These settings were tested. The test stopped at the SSH host key.";
    case "failed":
      return "These settings were tested and the test failed.";
    default:
      return unknownKind(fresh.outcome, "These settings were tested.", "check outcome");
  }
}
