import type { ServiceError } from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import { FocusSignal } from "../focus.svelte";
import type { FormValues } from "./form";
import { fieldInUse, type FieldErrors } from "./validate";

/** What the problems are about. */
export interface FieldProblemsHost {
  readonly values: FormValues;
  /** What the checks of the window find in the form as it is now. */
  readonly found: FieldErrors;
}

/**
 * The problems beside the fields: what they are, and when each may show. A problem shows after the
 * person left its field or tried to go on.
 */
export class FieldProblems {
  readonly #host: FieldProblemsHost;
  #left = $state<Record<string, boolean>>({});
  /** The person tried to go on, so every problem shows. */
  attempted = $state(false);
  /** Problems from a request that concerned one field, such as a file chooser. */
  #told = $state<Record<string, string>>({});
  /** Moves focus to the first field with a problem. */
  readonly focusFirst = new FocusSignal();
  /** The fields left since the pointer went down, or null while it is up. */
  #leftWhilePressed: string[] | null = null;

  constructor(host: FieldProblemsHost) {
    this.#host = host;
  }

  /** Only a problem with a field in use can block. A hidden field's old answer waits for its return. */
  all: FieldErrors = $derived.by(() => ({
    ...this.#host.found,
    ...Object.fromEntries(
      Object.entries(this.#told).filter(([field]) => fieldInUse(this.#host.values, field)),
    ),
  }));

  /** The problem to show beside a field. */
  of(field: string): string | null {
    if (this.attempted || this.#left[field]) return this.all[field] ?? null;
    return fieldInUse(this.#host.values, field) ? (this.#told[field] ?? null) : null;
  }

  /**
   * The person left a field, so its problem may show. A message moves what is below it. While the
   * pointer is down that would lose the click that is being made, so it waits for `released`.
   */
  leave(field: string): void {
    if (this.#leftWhilePressed) this.#leftWhilePressed.push(field);
    else if (!this.#left[field]) this.#left[field] = true;
  }

  pressed(): void {
    this.#leftWhilePressed ??= [];
  }

  released(): void {
    const left = this.#leftWhilePressed ?? [];
    this.#leftWhilePressed = null;
    for (const field of left) this.leave(field);
  }

  /** Puts a message beside a field without saying it aloud. */
  tell(field: string, message: string): void {
    this.#told = { ...this.#told, [field]: message };
    this.#left[field] = true;
  }

  /** Shows a failure beside the field it concerned and says it aloud. */
  fail(field: string, { message }: Pick<ServiceError, "message">): void {
    this.tell(field, message);
    announcer.say(message, "assertive");
  }

  /** Forgets what was told about these fields. */
  clear(...fields: string[]): void {
    if (!fields.some((field) => this.#told[field])) return;
    this.#told = Object.fromEntries(
      Object.entries(this.#told).filter(([field]) => !fields.includes(field)),
    );
  }

  /** Shows every problem and moves to the first. */
  showAll(): void {
    this.attempted = true;
    this.focusFirst.request();
  }

  /** Starts over, for a form that was loaded again. */
  reset(): void {
    this.attempted = false;
    this.#left = {};
    this.#told = {};
  }
}
