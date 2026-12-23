import { failureOf, parseAnswer, type Failure } from "./model";
import type { ViewResult } from "./load";
import type { loadResult } from "./load";

export type Phase =
  | { kind: "waiting" }
  | { kind: "loading" }
  | { kind: "result"; result: ViewResult }
  /** The host does not pass calls on, or the agent this belongs to has stopped. */
  | { kind: "unreachable"; reason: string | null }
  | { kind: "standalone" }
  | { kind: "cancelled" }
  | { kind: "closed" }
  | Failure;

/** What the session needs of the host. The bridge provides it. */
export interface HostPort {
  canCallTools: boolean;
  callTool(name: "read_view" | "open_workspace", args: Record<string, unknown>): Promise<unknown>;
}

function reasonOf(error: unknown): string | null {
  return error instanceof Error ? error.message : null;
}

/** What the view shows, and how a message from the host changes it. */
export class ViewSession {
  phase = $state<Phase>({ kind: "waiting" });
  /** Counts what the host sent, so that late rows of an earlier result are left out. */
  #turn = 0;
  readonly #load: typeof loadResult;

  constructor(load: typeof loadResult) {
    this.#load = load;
  }

  show(next: Phase): void {
    this.#turn += 1;
    this.phase = next;
  }

  /** The host's answer to the tool call: a ticket to read, or a failure to show. */
  async answer(host: HostPort, answer: unknown): Promise<void> {
    const parsed = parseAnswer(answer);
    if (parsed.kind !== "ticket") return this.show(parsed);
    if (!host.canCallTools) return this.show({ kind: "unreachable", reason: null });
    this.show({ kind: "loading" });
    const mine = this.#turn;
    let next: Phase;
    try {
      next = await this.#load(parsed.ticket, (ticket, page) =>
        host.callTool("read_view", { ticket, page }),
      );
    } catch (error) {
      next = { kind: "unreachable", reason: reasonOf(error) };
    }
    if (mine === this.#turn) this.show(next);
  }

  /** Resolves to what went wrong, or null when Mirno was opened. */
  async openTab(host: HostPort | null, artifactId: string): Promise<string | null> {
    try {
      return failureOf(await host?.callTool("open_workspace", { artifactId }))?.message ?? null;
    } catch (error) {
      return `Mirno was not opened. ${reasonOf(error) ?? ""}`.trim();
    }
  }
}
