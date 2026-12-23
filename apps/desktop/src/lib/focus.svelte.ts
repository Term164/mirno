/**
 * Asks a view to take the keyboard focus. The asker calls `request`; the view that owns the field
 * calls `consume` in an effect. Each request is answered once: by the view that is there, or by
 * the next one to appear. A view that is shown again does not answer an old one.
 */
export class FocusSignal {
  #requests = $state(0);
  #answered = 0;

  request(): void {
    this.#requests += 1;
  }

  consume(focus: () => void): void {
    if (this.#requests === this.#answered) return;
    this.#answered = this.#requests;
    focus();
  }
}
