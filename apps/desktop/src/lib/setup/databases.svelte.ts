import type { CheckReport } from "@mirno/contracts";
import type { FormValues } from "./form";

/** What the choice of databases needs of the window around it. */
export interface DatabasePickerHost {
  readonly values: FormValues;
  readonly editing: boolean;
  /** Stands for the server and the login, whatever database is named. */
  readonly serverKey: string;
  /** Databases of this server that are in Mirno already, besides the one in the form. */
  readonly sameServer: readonly string[];
}

/**
 * The databases of a server, for a person to pick from. For a new connection the first pick takes
 * the place of the database in the form, so everything that looks at one database looks at that.
 */
export class DatabasePicker {
  readonly #host: DatabasePickerHost;
  #listed = $state.raw<{ server: string; names: string[]; report: CheckReport } | null>(null);
  /** In the order of the list. */
  #picked = $state.raw<string[]>([]);
  /** Those that appeared since the list was last looked at, for as long as this window is open. */
  #new = $state.raw<string[]>([]);
  search = $state("");
  /** The person went on without a pick. */
  missing = $state(false);

  constructor(host: DatabasePickerHost) {
    this.#host = host;
  }

  /** Keeps what a check found, for as long as the form leads to that server. */
  record(report: CheckReport, server: string): void {
    if (!report.databases) return;
    if (this.#listed?.server !== server) this.#start();
    this.#listed = { server, names: report.databases, report };
    this.#picked = this.#picked.filter((name) => report.databases?.includes(name));
    // The service calls a database new only once, and the list can be read again.
    this.#new = [...this.#new, ...report.newDatabases];
  }

  #start(): void {
    this.#picked = [];
    this.#new = [];
    this.search = "";
    this.missing = false;
  }

  /** The databases that can be picked, or null when no check of this server listed them. */
  names: string[] | null = $derived.by(() => {
    if (this.#listed?.server !== this.#host.serverKey) return null;
    if (!this.#host.editing) return this.#listed.names;
    const here = [this.#host.values.database.trim(), ...this.#host.sameServer];
    return this.#listed.names.filter((name) => !here.includes(name));
  });

  shown: string[] = $derived.by(() => {
    const text = this.search.trim().toLowerCase();
    return (this.names ?? []).filter((name) => name.toLowerCase().includes(text));
  });

  /** What is picked. A database typed over the first pick takes the place of all of them. */
  picked: string[] = $derived.by(() => {
    if (this.names === null) return [];
    const typed = this.#host.values.database.trim();
    const replaced = !this.#host.editing && typed !== "" && typed !== this.#picked[0];
    return replaced ? [] : this.#picked;
  });

  /** Several databases are added at once. */
  get several(): boolean {
    return !this.#host.editing && this.picked.length > 1;
  }

  /** Whether a new connection shows the list: no database is typed, or the picks came from it. */
  get offered(): boolean {
    if (this.#host.editing || this.names === null) return false;
    return this.#host.values.database.trim() === "" || this.picked.length > 0;
  }

  /** What the check that listed them had to say, so the same is not said twice. */
  get report(): CheckReport | null {
    return this.names === null ? null : (this.#listed?.report ?? null);
  }

  /** Everything the server listed, with what is in Mirno already. */
  get listed(): readonly string[] {
    return this.names === null ? [] : (this.#listed?.names ?? []);
  }

  isNew(name: string): boolean {
    return this.#new.includes(name);
  }

  isPicked(name: string): boolean {
    return this.picked.includes(name);
  }

  toggle(name: string): void {
    const before = this.picked;
    this.#pick(before.includes(name) ? before.filter((n) => n !== name) : [...before, name]);
  }

  /** Picks everything the search leaves, or none of it when all of it is picked. */
  toggleShown(): void {
    const others = this.picked.filter((name) => !this.shown.includes(name));
    this.#pick(this.allShownPicked ? others : [...others, ...this.shown]);
  }

  get allShownPicked(): boolean {
    return this.shown.length > 0 && this.shown.every((name) => this.isPicked(name));
  }

  #pick(names: readonly string[]): void {
    const { values, editing } = this.#host;
    this.#picked = (this.names ?? []).filter((name) => names.includes(name));
    this.missing = false;
    if (!editing && values.database.trim() !== "") values.database = this.#picked[0] ?? "";
  }

  /** Puts the first pick into the form. False when there is none. */
  use(): boolean {
    const { values } = this.#host;
    if (this.names?.length === 1 && this.#picked.length === 0) this.#picked = [...this.names];
    const first = this.#picked[0];
    this.missing = first === undefined;
    if (first === undefined) return false;
    values.database = first;
    // That is decided for one database at a time.
    if (this.#picked.length > 1 && values.agentReads === "withoutAsking") values.agentReads = "ask";
    return true;
  }

  /** After the picks were added. What is new stays marked. */
  clear(): void {
    this.#picked = [];
    this.search = "";
    this.missing = false;
  }
}
