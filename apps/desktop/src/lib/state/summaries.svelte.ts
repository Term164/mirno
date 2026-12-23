import type { SummaryDraft, ThreadId } from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import type { StateHost } from "./host";

type SummariesHost = Pick<StateHost, "client" | "report">;

/** What an agent has not seen of a thread, and what the person makes of it. */
export interface SummaryOffer {
  readonly draft: SummaryDraft;
  /** The text as the person has it now. Null until they open it: then nothing goes along. */
  readonly text: string | null;
  /** More was answered since they changed the text. */
  readonly isBehind: boolean;
}

const keyOf = (threadId: ThreadId, providerId: string): string => `${threadId} ${providerId}`;

/**
 * An offer with the newest draft. What the person wrote stays. A text they only opened is not what
 * they would send now, so they open the new one.
 */
function renewed(before: SummaryOffer | undefined, draft: SummaryDraft): SummaryOffer {
  if (!before || before.text === null) return { draft, text: null, isBehind: false };
  if (before.draft.text === draft.text) return before;
  const isTheirs = before.text !== before.draft.text;
  return { draft, text: isTheirs ? before.text : null, isBehind: isTheirs };
}

/** Summaries for an agent that takes over from another, one for each thread and agent. */
export class SummariesState {
  readonly #host: SummariesHost;
  readonly #offers = new SvelteMap<string, SummaryOffer>();
  /** Only the answer to the newest request about an agent in a thread counts. */
  readonly #requests = new Map<string, number>();

  constructor(host: SummariesHost) {
    this.#host = host;
  }

  offer(threadId: ThreadId, providerId: string): SummaryOffer | null {
    return this.#offers.get(keyOf(threadId, providerId)) ?? null;
  }

  /** Asks what the agent has missed. */
  async look(threadId: ThreadId, providerId: string): Promise<void> {
    const key = keyOf(threadId, providerId);
    const request = (this.#requests.get(key) ?? 0) + 1;
    this.#requests.set(key, request);
    try {
      const { draft } = await this.#host.client.request({
        kind: "draftSummary",
        threadId,
        providerId,
      });
      if (this.#requests.get(key) !== request) return;
      if (!draft) this.#offers.delete(key);
      else this.#offers.set(key, renewed(this.#offers.get(key), draft));
    } catch (error) {
      if (this.#requests.get(key) === request) this.#host.report(error);
    }
  }

  /** Opens the newest draft. From here on the text goes along with the next message. */
  review(threadId: ThreadId, providerId: string): void {
    const offer = this.offer(threadId, providerId);
    if (offer)
      this.#offers.set(keyOf(threadId, providerId), {
        ...offer,
        text: offer.draft.text,
        isBehind: false,
      });
  }

  write(threadId: ThreadId, providerId: string, text: string): void {
    this.#change(threadId, providerId, text);
  }

  leaveOut(threadId: ThreadId, providerId: string): void {
    this.#change(threadId, providerId, null);
  }

  #change(threadId: ThreadId, providerId: string, text: string | null): void {
    const offer = this.offer(threadId, providerId);
    if (offer) this.#offers.set(keyOf(threadId, providerId), { ...offer, text });
  }

  /** The agent got the message, so there is nothing to offer until it misses more. */
  sent(threadId: ThreadId, providerId: string): void {
    const key = keyOf(threadId, providerId);
    this.#requests.set(key, (this.#requests.get(key) ?? 0) + 1);
    this.#offers.delete(key);
  }
}
