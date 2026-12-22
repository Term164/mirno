import type { CheckStepKind, IdentityFinding, SecretState, StepStatus } from "@mirno/contracts";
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
  }
}
