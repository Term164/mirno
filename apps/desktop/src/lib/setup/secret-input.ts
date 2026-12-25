import type { SecretChange, SecretState, SecretStates } from "@mirno/contracts";
import { usesChangePassword, usesPassphrase, usesPassword, type FormValues } from "./form";

export const SECRET_KINDS = ["password", "changePassword", "sshPassphrase"] as const;
export type SecretKind = (typeof SECRET_KINDS)[number];
/** One thing for each secret. */
export type EachSecret<T> = Record<SecretKind, T>;

export function eachSecret<T>(make: (kind: SecretKind) => T): EachSecret<T> {
  return {
    password: make("password"),
    changePassword: make("changePassword"),
    sshPassphrase: make("sshPassphrase"),
  };
}

const SECRET_NAMES: EachSecret<string> = {
  password: "password",
  changePassword: "password for changes",
  sshPassphrase: "key passphrase",
};

export function secretName(kind: SecretKind): string {
  return SECRET_NAMES[kind];
}

export interface SecretInput {
  change: "keep" | "clear" | "set";
  /** The typed text. It lives here and in the field that edits it, and nowhere else. */
  text: string;
}

export function noSecretInput(): SecretInput {
  return { change: "keep", text: "" };
}

/** True when the person has asked for something other than leaving the secret alone. */
export function secretTouched(input: SecretInput): boolean {
  return input.change === "clear" || (input.change === "set" && input.text !== "");
}

function secretChangeOf(input: SecretInput): SecretChange {
  if (input.change === "clear") return { kind: "clear" };
  if (input.change === "set" && input.text !== "") return { kind: "set", value: input.text };
  return { kind: "keep" };
}

export function usesSecret(values: FormValues, kind: SecretKind): boolean {
  switch (kind) {
    case "password":
      return usesPassword(values);
    case "changePassword":
      return usesChangePassword(values);
    case "sshPassphrase":
      return usesPassphrase(values);
  }
}

/**
 * The changes for a request. A secret the connection no longer takes is cleared when one is
 * held, so switching to SQLite or to the SSH agent does not leave an unused secret behind.
 */
export function secretChanges(
  values: FormValues,
  inputs: EachSecret<SecretInput>,
  states: SecretStates,
): EachSecret<SecretChange> {
  const leaving = (state: SecretState): SecretChange =>
    state === "notSet" ? { kind: "keep" } : { kind: "clear" };
  return eachSecret((kind) =>
    usesSecret(values, kind) ? secretChangeOf(inputs[kind]) : leaving(states[kind]),
  );
}
