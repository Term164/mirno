/** Answers the caller still wants: asks `begin()` before a request, and `current()` once it is answered. */
export type Ticket = () => boolean;

/**
 * Lets only the answer to the newest request count. A request that was overtaken, or that
 * `invalidate()` ended, finds its ticket stale and drops its answer.
 */
export class Latest {
  #count = 0;

  /** Whether any request was ever started. */
  get used(): boolean {
    return this.#count > 0;
  }

  /** Starts a request. Every earlier ticket turns stale. */
  begin(): Ticket {
    const mine = ++this.#count;
    return () => mine === this.#count;
  }

  /** Turns every ticket stale without starting a request. */
  invalidate(): void {
    this.#count += 1;
  }
}

/** One `Latest` for each key, for requests that overtake only those with the same key. */
export class LatestByKey<K> {
  readonly #by = new Map<K, Latest>();

  begin(key: K): Ticket {
    let latest = this.#by.get(key);
    if (!latest) {
      latest = new Latest();
      this.#by.set(key, latest);
    }
    return latest.begin();
  }

  invalidate(key: K): void {
    this.#by.get(key)?.invalidate();
  }

  /** Forgets the key. Its tickets turn stale. */
  drop(key: K): void {
    this.#by.get(key)?.invalidate();
    this.#by.delete(key);
  }
}
