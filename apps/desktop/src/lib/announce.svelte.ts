/** Messages for the live regions. Query completion is polite, errors are assertive. */
class Announcer {
  polite = $state("");
  assertive = $state("");
  #tick = 0;

  say(message: string, urgency: "polite" | "assertive" = "polite"): void {
    this.#tick += 1;
    // A trailing zero-width space makes repeated messages register as a change.
    const text = this.#tick % 2 === 0 ? `${message}\u200b` : message;
    if (urgency === "assertive") this.assertive = text;
    else this.polite = text;
  }
}

export const announcer = new Announcer();
