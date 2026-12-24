/**
 * A list is fetched, and events change it too. An event that arrives while a request is out is
 * newer than the answer, so the answer must not overwrite it. `Arrivals` keeps what arrived, and
 * `fetch` lays it over the answer.
 */
export class Arrivals<T extends { id: string }> {
  /** One map for each request that is out. `null` is an item that was taken away. */
  readonly #watching = new Set<Map<string, T | null>>();

  /** An event brought this item. */
  arrived(item: T): void {
    for (const since of this.#watching) since.set(item.id, item);
  }

  /** An event took this item away. */
  gone(id: string): void {
    for (const since of this.#watching) since.set(id, null);
  }

  /** The answer to `request`, with what arrived and what went away meanwhile laid over it. */
  async fetch(request: () => Promise<readonly T[]>): Promise<T[]> {
    const since = new Map<string, T | null>();
    this.#watching.add(since);
    try {
      const answer = await request();
      const merged = answer.flatMap((item) => {
        const news = since.get(item.id);
        return news === undefined ? [item] : news === null ? [] : [news];
      });
      const listed = new Set(answer.map((item) => item.id));
      for (const [id, news] of since) if (news && !listed.has(id)) merged.push(news);
      return merged;
    } finally {
      this.#watching.delete(since);
    }
  }
}
