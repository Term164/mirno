import type { QueryParam, ServiceError, StatementSpan } from "@mirno/contracts";
import { locateStatements, type LocatedStatement } from "../statements";

/** What an editor needs from the service. */
export interface EditorPorts {
  /** Splits this exact text into statements. */
  analyze: (sql: string) => Promise<StatementSpan[]>;
  /** Stores the text, its parameters and, when given, a new title. */
  store: (sql: string, params: QueryParam[], title: string | null) => Promise<void>;
  describe: (error: unknown) => ServiceError;
  delays: { saveMs: number; analysisMs: number };
}

/**
 * What a person typed in one tab. It is the only owner of the text, so an analysis always belongs
 * to the text it was made for, and a save can neither be lost nor overtaken by an older one.
 */
export class EditorDocument {
  readonly #ports: EditorPorts;
  #text = $state("");
  #params = $state.raw<QueryParam[]>([]);
  /** The last analysis and its text. May be older than the text on screen. */
  #analysis = $state.raw<{ text: string; statements: LocatedStatement[] } | null>(null);
  saveError = $state.raw<ServiceError | null>(null);
  #edits = 0;
  #savedEdits = 0;
  #saving: Promise<void> = Promise.resolve();
  #saveTimer: ReturnType<typeof setTimeout> | null = null;
  #analysisTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(text: string, params: QueryParam[], ports: EditorPorts) {
    this.#text = text;
    this.#params = params;
    this.#ports = ports;
  }

  get text(): string {
    return this.#text;
  }

  get params(): QueryParam[] {
    return this.#params;
  }

  get dirty(): boolean {
    return this.#edits !== this.#savedEdits;
  }

  /** For display only. While someone types it lags behind; a run asks for `statementsOf`. */
  get statements(): readonly LocatedStatement[] {
    return this.#analysis?.statements ?? [];
  }

  setText(text: string): void {
    if (text === this.#text) return;
    this.#text = text;
    this.#edited();
    this.refresh();
  }

  setParams(params: QueryParam[]): void {
    this.#params = params;
    this.#edited();
  }

  /** The statements of exactly this text. */
  async statementsOf(text: string): Promise<readonly LocatedStatement[]> {
    if (this.#analysis?.text === text) return this.#analysis.statements;
    const statements = locateStatements(text, await this.#ports.analyze(text));
    if (text === this.#text) this.#analysis = { text, statements };
    return statements;
  }

  /** Brings the displayed statements up to date once typing pauses. */
  refresh(): void {
    if (this.#analysisTimer) clearTimeout(this.#analysisTimer);
    this.#analysisTimer = setTimeout(() => {
      this.#analysisTimer = null;
      // The display keeps the last answer when the service cannot be asked. A run reports it.
      this.statementsOf(this.#text).catch(() => undefined);
    }, this.#ports.delays.analysisMs);
  }

  /** Stores what is on screen now, after any save already on its way. Rejects when it fails. */
  save(title: string | null = null): Promise<void> {
    if (this.#saveTimer) clearTimeout(this.#saveTimer);
    this.#saveTimer = null;
    const write = async (): Promise<void> => {
      if (!this.dirty && title === null) return;
      const edits = this.#edits;
      try {
        await this.#ports.store(this.#text, this.#params, title);
        this.#savedEdits = edits;
        this.saveError = null;
      } catch (error) {
        this.saveError = this.#ports.describe(error);
        throw error;
      }
    };
    const next = this.#saving.then(write, write);
    this.#saving = next;
    // The caller sees the failure. Nobody waits for the chain itself.
    next.catch(() => undefined);
    return next;
  }

  /** Stores everything, also what is typed while a save is on its way. */
  async flush(): Promise<void> {
    do await this.save();
    while (this.dirty);
  }

  /** Stops the timers of a tab that is gone. Anything unsaved is dropped. */
  dispose(): void {
    if (this.#saveTimer) clearTimeout(this.#saveTimer);
    if (this.#analysisTimer) clearTimeout(this.#analysisTimer);
    this.#saveTimer = null;
    this.#analysisTimer = null;
  }

  #edited(): void {
    this.#edits += 1;
    if (this.#saveTimer) clearTimeout(this.#saveTimer);
    this.#saveTimer = setTimeout(
      () => void this.save().catch(() => undefined),
      this.#ports.delays.saveMs,
    );
  }
}
