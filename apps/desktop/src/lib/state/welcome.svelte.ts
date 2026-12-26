import { toServiceError, type Connection, type ServiceError } from "@mirno/contracts";
import { prefs } from "../prefs.svelte";
import type { AppState } from "./app.svelte";

/** The screens of the welcome, in their order. */
export const WELCOME_STEPS = ["hello", "agent", "database", "question"] as const;
export type WelcomeStep = (typeof WELCOME_STEPS)[number];

type WelcomeHost = Pick<
  AppState,
  "client" | "connections" | "connectionChanged" | "selectProject" | "addTarget" | "trySetup"
>;

/**
 * What a person sees when they open Mirno for the first time: what it is, their agent, a database,
 * and a first question. It decides nothing they cannot change later, and they can leave any time.
 */
export class WelcomeState {
  readonly #host: WelcomeHost;
  /** The screen that shows, or null when the welcome is closed. */
  step = $state<WelcomeStep | null>(null);
  adding = $state(false);
  /** The person went to the setup window to connect a database of their own. */
  settingUp = $state(false);
  problem = $state.raw<ServiceError | null>(null);

  constructor(host: WelcomeHost) {
    this.#host = host;
  }

  readonly number = $derived.by(() => (this.step ? WELCOME_STEPS.indexOf(this.step) + 1 : 0));
  readonly previous = $derived.by(() => WELCOME_STEPS[this.number - 2] ?? null);

  /** The window knows its connections now. Someone who has one does not need a welcome. */
  started(): void {
    if (!prefs.welcomed && this.#host.connections.list.length === 0) this.show();
  }

  show(): void {
    this.problem = null;
    this.settingUp = false;
    this.step = WELCOME_STEPS[0];
  }

  next(): void {
    const next = WELCOME_STEPS[this.number];
    if (next) this.step = next;
    else this.finish();
  }

  back(): void {
    if (this.previous) this.step = this.previous;
  }

  /** Closes it, at the end or before. It does not come back by itself. */
  finish(): void {
    this.step = null;
    prefs.setWelcomed(true);
  }

  /** A connection came that was not there before. */
  connected(connection: Connection): void {
    if (this.step !== "database" || this.adding) return;
    this.settingUp = false;
    void this.#host.selectProject(connection.projectId);
    this.next();
  }

  /** Passwords belong in the setup window only, so a database is connected there. */
  async connectOwn(): Promise<void> {
    this.problem = null;
    this.problem = await this.#host.trySetup({ projectId: this.#host.addTarget });
    this.settingUp = this.problem === null;
  }

  async addSample(): Promise<void> {
    if (this.adding) return;
    this.adding = true;
    this.settingUp = false;
    this.problem = null;
    try {
      const { connection } = await this.#host.client.request({ kind: "addSample" });
      this.#host.connectionChanged(connection);
      // Its tables load while the person reads on.
      void this.#host.selectProject(connection.projectId);
      if (this.step === "database") this.next();
    } catch (error) {
      this.problem = toServiceError(error);
    } finally {
      this.adding = false;
    }
  }
}
