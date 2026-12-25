import type { SecretChange, SecretState, SecretStates } from "@mirno/contracts";
import { type FormValues } from "./form";
import {
  SECRET_KINDS,
  eachSecret,
  noSecretInput,
  secretChanges,
  secretTouched,
  type EachSecret,
  type SecretInput,
  type SecretKind,
} from "./secret-input";

/**
 * The typed secrets and what the service holds for them. The text lives here and in the field that
 * edits it. It is compared only as text and never kept in a derived value.
 */
export class SecretFields {
  readonly #inputs = $state<EachSecret<SecretInput>>(eachSecret(noSecretInput));
  states = $state.raw<SecretStates>(eachSecret(() => "notSet"));
  /** Counts the edits of each secret, so a form key can tell that one changed without holding it. */
  readonly #edits = $state<EachSecret<number>>(eachSecret(() => 0));

  get inputs(): EachSecret<SecretInput> {
    return this.#inputs;
  }

  input(kind: SecretKind): SecretInput {
    return this.#inputs[kind];
  }

  state(kind: SecretKind): SecretState {
    return this.states[kind];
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

  #forget(kind: SecretKind): void {
    this.#edits[kind] += 1;
    this.#inputs[kind] = noSecretInput();
  }

  /** Forgets every typed text. */
  drop(): void {
    for (const kind of SECRET_KINDS) this.#forget(kind);
  }

  /** Forgets a typed text that was sent, unless the person has typed something else since. */
  dropSent(sent: EachSecret<SecretInput>): void {
    for (const kind of SECRET_KINDS) {
      if (same(this.input(kind), sent[kind])) this.#forget(kind);
    }
  }

  /** A copy of what the request will carry, taken before it goes. */
  snapshot(): EachSecret<SecretInput> {
    return eachSecret((kind) => ({ ...this.input(kind) }));
  }

  get touched(): boolean {
    return SECRET_KINDS.some((kind) => secretTouched(this.input(kind)));
  }

  changes(
    values: FormValues,
    from: EachSecret<SecretInput> = this.#inputs,
  ): EachSecret<SecretChange> {
    return secretChanges(values, from, this.states);
  }
}

function same(a: SecretInput, b: SecretInput): boolean {
  return a.change === b.change && a.text === b.text;
}
