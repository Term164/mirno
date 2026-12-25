import { defaults } from "@mirno/contracts";

/** What a grid says: `spoken` is read out, `shown` stands in the toolbar for a moment. */
export class Announcer {
  spoken = $state("");
  shown = $state("");
  #timer: ReturnType<typeof setTimeout> | undefined;

  /** For something that a person who sees the grid sees happen. */
  say(message: string): void {
    this.spoken = message;
  }

  /** For something nobody sees happen, such as a copy. */
  tell(message: string, notice = message): void {
    this.spoken = message;
    this.shown = notice;
    this.stop();
    this.#timer = setTimeout(() => (this.shown = ""), defaults.grid.noticeMs);
  }

  stop(): void {
    clearTimeout(this.#timer);
  }
}
