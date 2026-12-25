import type { HostKeyFinding } from "@mirno/contracts";
import { type FormValues } from "./form";

/** The SSH host and port a key belongs to. */
export function hostPortOf(values: FormValues): string {
  return `${values.sshHost.trim().toLowerCase()}|${values.sshPort.trim()}`;
}

/** Host keys the person accepted, or that came with the loaded draft, by SSH host and port. */
export class HostKeyPins {
  readonly #values: () => FormValues;
  #pins = $state.raw<Record<string, string>>({});
  #initial = $state.raw("{}");
  #saved: Record<string, string> = {};

  constructor(values: () => FormValues) {
    this.#values = values;
  }

  /** The pinned key for the host and port in the form, or empty when there is none. */
  get key(): string {
    return this.#pins[hostPortOf(this.#values())] ?? "";
  }

  /** True when keys are pinned, but none for the host and port in the form. */
  get dropped(): boolean {
    return this.key === "" && Object.keys(this.#pins).length > 0;
  }

  /** The pins differ from what the service holds. */
  get changed(): boolean {
    return JSON.stringify(this.#pins) !== this.#initial;
  }

  /**
   * The key a changed host key replaces, or null for a first-time key. The service's answer
   * decides. The form's own pin for this host and port adds a warning the service could not know.
   */
  changedFrom(finding: HostKeyFinding): string | null {
    if (finding.pinnedFingerprint !== null) return finding.pinnedFingerprint;
    const known = this.key;
    return known !== "" && known !== finding.fingerprint ? known : null;
  }

  pin(fingerprint: string): void {
    this.#pins = { ...this.#pins, [hostPortOf(this.#values())]: fingerprint };
  }

  /** A copy of the pins, taken before a save request. */
  snapshot(): Record<string, string> {
    return { ...this.#pins };
  }

  /** Starts again from the key that came with the values. */
  adopt(values: FormValues): void {
    this.markSaved(values.sshHostKey === "" ? {} : { [hostPortOf(values)]: values.sshHostKey });
    this.#pins = { ...this.#saved };
  }

  /** Records which pins the service holds. Later pins in the form stay unsaved. */
  markSaved(pins: Record<string, string>): void {
    this.#saved = pins;
    this.#initial = JSON.stringify(pins);
  }
}
