import { FocusSignal } from "../focus.svelte";
import type { Caret } from "../statements";

/** How the SQL of a tab is shown: in the editor or on one line, and where the caret is in it. */
export class SqlView {
  caret = $state.raw<Caret>({ cursor: 0, from: 0, to: 0 });
  /** The person came for the rows, so the SQL takes one line. */
  folded = $state(false);
  /** Asks the editor to take focus. */
  readonly focus = new FocusSignal();
  #openedOnPurpose = false;

  /** Shows the editor in full, with the caret in it. */
  open(): void {
    this.#openedOnPurpose = true;
    this.folded = false;
    this.focus.request();
  }

  /** Puts the SQL on one line, unless the person opened the editor. */
  foldUnlessOpened(): void {
    if (!this.#openedOnPurpose) this.folded = true;
  }
}
