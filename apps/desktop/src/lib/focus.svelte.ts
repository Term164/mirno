/**
 * Asks a view to take the keyboard focus. The asker calls `request`; the view that owns the field
 * calls `consume` in an effect, and `focus` runs once for each request made since it last ran.
 */
export class FocusSignal {
  #requests = $state(0);

  request(): void {
    this.#requests += 1;
  }

  /** One listener per view. A request made before the view exists is answered when it mounts. */
  listener(): { consume: (focus: () => void) => void } {
    let handled = 0;
    return {
      consume: (focus) => {
        if (this.#requests === handled) return;
        handled = this.#requests;
        focus();
      },
    };
  }
}
