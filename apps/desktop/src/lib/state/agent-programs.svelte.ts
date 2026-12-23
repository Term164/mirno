import { toServiceError, type Provider, type ServiceError } from "@mirno/contracts";
import type { StateHost } from "./host";

/** Which program Mirno starts for an agent. A person picks it in a file dialog of the system. */
export class AgentProgramsState {
  readonly #host: Pick<StateHost, "client">;
  readonly #changed: (provider: Provider) => void;
  /** The provider whose dialog is open, or whose program is looked at. */
  busy = $state<string | null>(null);
  /** The last failure, and the provider it was about. */
  failure = $state.raw<{ providerId: string; error: ServiceError } | null>(null);

  constructor(host: Pick<StateHost, "client">, changed: (provider: Provider) => void) {
    this.#host = host;
    this.#changed = changed;
  }

  /** The answer can take as long as the person does. Null when nothing was picked. */
  async choose(providerId: string): Promise<Provider | null> {
    return this.#ask(providerId, async () => {
      const request = { kind: "chooseProgram" as const, providerId };
      return (await this.#host.client.request(request)).provider;
    });
  }

  async forget(providerId: string): Promise<Provider | null> {
    return this.#ask(providerId, async () => {
      const request = { kind: "forgetProgram" as const, providerId };
      return (await this.#host.client.request(request)).provider;
    });
  }

  async #ask(providerId: string, ask: () => Promise<Provider | null>): Promise<Provider | null> {
    if (this.busy !== null) return null;
    this.busy = providerId;
    this.failure = null;
    try {
      const provider = await ask();
      if (provider) this.#changed(provider);
      return provider;
    } catch (error) {
      this.failure = { providerId, error: toServiceError(error) };
      return null;
    } finally {
      this.busy = null;
    }
  }
}
