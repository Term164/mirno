import {
  toServiceError,
  type HelpPlace,
  type MenuAction,
  type ServiceError,
  type UpdateCheck,
} from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import type { StateHost } from "./host";

/** Whether there is a newer version, what a person can share about a problem, and where to read on. */
export class HelpState {
  readonly #host: Pick<StateHost, "client">;
  /** Whether everyone can open the pages of Mirno on the web. Until then nothing leads there. */
  publicPages = $state(false);
  checking = $state(false);
  /** The last answer. Null before the first one. */
  update = $state.raw<UpdateCheck | null>(null);
  problem = $state.raw<ServiceError | null>(null);
  /** What a person picked in the menu bar, until the window has done it. */
  picked = $state.raw<MenuAction | null>(null);

  constructor(host: Pick<StateHost, "client">) {
    this.#host = host;
  }

  /** The newer version, if one is known. */
  get newer(): string | null {
    return this.update?.kind === "available" ? this.update.version : null;
  }

  /** `quietly` is for the look at the start: the person did not ask, so a failure is not news. */
  async check({ quietly = false } = {}): Promise<void> {
    if (this.checking) return;
    this.checking = true;
    this.problem = null;
    try {
      const { update } = await this.#host.client.request({ kind: "checkForUpdate" });
      this.update = update;
      if (!quietly) announcer.say(updateText(update));
    } catch (error) {
      if (!quietly) this.problem = toServiceError(error);
    } finally {
      this.checking = false;
    }
  }

  async report(): Promise<string | null> {
    this.problem = null;
    try {
      return (await this.#host.client.request({ kind: "getProblemReport" })).report;
    } catch (error) {
      this.problem = toServiceError(error);
      return null;
    }
  }

  async open(place: HelpPlace): Promise<void> {
    this.problem = null;
    try {
      await this.#host.client.request({ kind: "openHelp", place });
    } catch (error) {
      this.problem = toServiceError(error);
    }
  }
}

export function updateText(update: UpdateCheck): string {
  return update.kind === "available"
    ? `Mirno ${update.version} is available.`
    : "This is the newest version.";
}
