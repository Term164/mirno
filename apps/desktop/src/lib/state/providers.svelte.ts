import type { MirnoClient, Provider, ProviderModel } from "@mirno/contracts";
import { prefs } from "../prefs.svelte";
import type { StateHost } from "./host";

type ProvidersHost = Pick<StateHost, "client" | "report">;

/** The agent programs the service knows, and which of them and which model the composer uses. */
export class ProvidersState {
  readonly #host: ProvidersHost;
  list = $state.raw<Provider[]>([]);
  refreshing = $state(false);

  constructor(host: ProvidersHost) {
    this.#host = host;
  }

  get #client(): MirnoClient {
    return this.#host.client;
  }

  find(id: string | null): Provider | null {
    return id ? (this.list.find((p) => p.id === id) ?? null) : null;
  }

  /** The program the person chose, else the first that is ready. */
  get selected(): Provider | null {
    const stored = this.find(prefs.provider);
    if (stored) return stored;
    return this.list.find((p) => p.status.kind === "ready") ?? this.list[0] ?? null;
  }

  /** The model the person chose, else the one the program would choose. Null when it lists none. */
  get model(): ProviderModel | null {
    const models = this.selected?.models ?? [];
    return models.find((model) => model.id === prefs.model) ?? models[0] ?? null;
  }

  /** The level the person chose, if the model has it. Null leaves it to the program. */
  get effort(): string | null {
    return prefs.effort && this.model?.efforts.includes(prefs.effort) ? prefs.effort : null;
  }

  /** Takes in a provider as the service now describes it. */
  patch(provider: Provider): void {
    this.list = this.list.map((p) => (p.id === provider.id ? provider : p));
  }

  async refresh(): Promise<void> {
    this.refreshing = true;
    try {
      const response = await this.#client.request({ kind: "listProviders", refresh: true });
      this.list = response.providers;
    } catch (error) {
      this.#host.report(error);
    } finally {
      this.refreshing = false;
    }
  }
}
