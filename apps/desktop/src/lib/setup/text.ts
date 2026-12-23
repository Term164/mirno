import {
  unknownKind,
  type CheckReport,
  type CheckStepKind,
  type IdentityFinding,
  type SecretState,
  type StepStatus,
} from "@mirno/contracts";
import type { SecretKind } from "./form";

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
};

export function stepLabel(step: CheckStepKind): string {
  return STEP_LABELS[step];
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

const SECRET_NAMES: Record<SecretKind, string> = {
  password: "password",
  sshPassphrase: "key passphrase",
};

export function secretName(kind: SecretKind): string {
  return SECRET_NAMES[kind];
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
      return `No ${name} is held for this server, user and route. This connection cannot log in until you enter it again.`;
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
      return catalog ? `Connected. ${catalog.message}` : "Connected.";
    }
    case "needsHostKey":
      return "The check stopped. Compare the SSH host key before going on.";
    case "failed":
      return "The check failed. The steps show where it stopped.";
    default:
      return unknownKind(
        report.outcome,
        "The check ended. The steps show what happened.",
        "check outcome",
      );
  }
}

/** The heading of a check result. */
export function checkTitle(report: CheckReport): string {
  switch (report.outcome) {
    case "connected":
      return tablesRead(report) ? "Connected" : "Connected, but the tables were not read";
    case "needsHostKey":
      return "Stopped before login";
    case "failed":
      return "The check failed";
    default:
      return unknownKind(report.outcome, "The check ended", "check outcome");
  }
}

/**
 * Whether exactly the settings in the form were checked: the address, account, encryption, SSH
 * route and restricted columns. A name or an environment does not change what a check finds.
 * `fresh` is the report for these settings, and `hadReport` says an earlier one exists for others.
 */
export function checkedNote(fresh: CheckReport | null, hadReport: boolean): string {
  if (!fresh) {
    return hadReport
      ? "You changed the settings after the last check. These settings have not been checked."
      : "These settings have not been checked.";
  }
  switch (fresh.outcome) {
    case "connected":
      return "These settings were checked. Mirno connected.";
    case "needsHostKey":
      return "These settings were checked. The check stopped at the SSH host key.";
    case "failed":
      return "These settings were checked and the check failed.";
    default:
      return unknownKind(fresh.outcome, "These settings were checked.", "check outcome");
  }
}
