/**
 * The requests a link has sent and not yet had answered. When the link drops they all end with one
 * answer, because a request is never sent again: it may have run.
 */
export class PendingRequests<Outcome> {
  readonly #waiting = new Map<string, (outcome: Outcome) => void>();

  /** Starts waiting for the answer to a request id. */
  add(requestId: string): Promise<Outcome> {
    return new Promise((resolve) => this.#waiting.set(requestId, resolve));
  }

  /** Gives the answer to the request that waits for it. An answer nobody waits for is dropped. */
  resolve(requestId: string, outcome: Outcome): void {
    const resolve = this.#waiting.get(requestId);
    if (!resolve) return;
    this.#waiting.delete(requestId);
    resolve(outcome);
  }

  /** Ends every request that still waits. */
  failAll(outcome: Outcome): void {
    for (const requestId of [...this.#waiting.keys()]) this.resolve(requestId, outcome);
  }
}
