import type { SecretChange, SecretState, SecretStates } from "@mirno/contracts";
import {
  noSecretInput,
  secretChanges,
  secretTouched,
  type FormValues,
  type SecretInput,
  type SecretKind,
} from "./form";

/**
 * The typed password and key passphrase and what the service holds for them. The text lives here
 * and in the field that edits it. It is compared only as text and never kept in a derived value.
 */
export class SecretFields {
  password = $state<SecretInput>(noSecretInput());
  passphrase = $state<SecretInput>(noSecretInput());
  states = $state.raw<SecretStates>({ password: "notSet", sshPassphrase: "notSet" });
  /** Counts the edits of each secret, so a form key can tell that one changed without holding it. */
  #edits = $state<Record<SecretKind, number>>({ password: 0, sshPassphrase: 0 });

  input(kind: SecretKind): SecretInput {
    return kind === "password" ? this.password : this.passphrase;
  }

  state(kind: SecretKind): SecretState {
    return kind === "password" ? this.states.password : this.states.sshPassphrase;
  }

  edits(kind: SecretKind): number {
    return this.#edits[kind];
  }

  /** Typing into a secret that is not yet set chooses to set it. Emptying it goes back to keep. */
  type(kind: SecretKind, text: string): void {
    const input = this.input(kind);
    this.#edits[kind] += 1;
    input.text = text;
    if (input.change === "clear") return;
    input.change = text === "" && this.state(kind) === "notSet" ? "keep" : "set";
  }

  choose(kind: SecretKind, change: SecretInput["change"]): void {
    const input = this.input(kind);
    this.#edits[kind] += 1;
    input.change = change;
    if (change !== "set") input.text = "";
  }

  /** Makes the person set the secret again, for example after the service refused the stored one. */
  demandNew(kind: SecretKind): void {
    this.#edits[kind] += 1;
    this.input(kind).change = "set";
  }

  replace(kind: SecretKind, input: SecretInput): void {
    this.#edits[kind] += 1;
    if (kind === "password") this.password = input;
    else this.passphrase = input;
  }

  /** Forgets both typed texts. */
  drop(): void {
    this.replace("password", noSecretInput());
    this.replace("sshPassphrase", noSecretInput());
  }

  /** Forgets a typed text that was sent, unless the person has typed something else since. */
  dropSent(sent: { password: SecretInput; passphrase: SecretInput }): void {
    if (same(this.password, sent.password)) this.replace("password", noSecretInput());
    if (same(this.passphrase, sent.passphrase)) this.replace("sshPassphrase", noSecretInput());
  }

  /** A copy of what the request will carry, taken before it goes. */
  snapshot(): { password: SecretInput; passphrase: SecretInput } {
    return { password: { ...this.password }, passphrase: { ...this.passphrase } };
  }

  get touched(): boolean {
    return secretTouched(this.password) || secretTouched(this.passphrase);
  }

  changes(
    values: FormValues,
    from: { password: SecretInput; passphrase: SecretInput } = this,
  ): { password: SecretChange; sshPassphrase: SecretChange } {
    return secretChanges(values, from.password, from.passphrase, this.states);
  }
}

function same(a: SecretInput, b: SecretInput): boolean {
  return a.change === b.change && a.text === b.text;
}
