import { defaults } from "@mirno/contracts";

/** The wall clock for countdowns and relative times. Tests may set `now`. */
export class Clock {
  now = $state(Date.now());
  #ticker: ReturnType<typeof setInterval> | null = null;

  start(): void {
    if (this.#ticker) return;
    this.#ticker = setInterval(() => (this.now = Date.now()), defaults.clock.tickMs);
  }

  stop(): void {
    if (this.#ticker) clearInterval(this.#ticker);
    this.#ticker = null;
  }
}
