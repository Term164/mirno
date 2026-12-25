import {
  defaults,
  type FoundTable,
  type RestrictedColumn,
  type SetupLimits,
} from "@mirno/contracts";
import { hides, isSameColumn } from "./form";

/** What the choice of columns needs of the window around it. */
export interface HiddenColumnsHost {
  readonly values: { restricted: RestrictedColumn[] };
  readonly limits: SetupLimits;
  /** What the last check of this database found, or null. */
  readonly tables: FoundTable[] | null;
  /** Stands for the database the tables belong to. */
  readonly endpointKey: string;
}

interface Candidate extends RestrictedColumn {
  looksSensitive: boolean;
}

/**
 * The columns agents never read, chosen from what a check found. The likely ones and the chosen
 * ones are listed. The others are behind a search, and a column that is ticked there stays where
 * it is until the search is closed.
 */
export class HiddenColumns {
  readonly #host: HiddenColumnsHost;
  /** Columns that are listed because they are or were hidden. */
  #kept = $state.raw<RestrictedColumn[]>([]);
  /** The database whose likely columns were suggested. */
  #suggestedFor: string | null = null;

  choosing = $state(false);
  search = $state("");

  constructor(host: HiddenColumnsHost) {
    this.#host = host;
  }

  #found: Candidate[] = $derived.by(() =>
    (this.#host.tables ?? []).flatMap(({ name: table, columns }) =>
      columns.map(({ name: column, looksSensitive }) => ({ table, column, looksSensitive })),
    ),
  );

  /** The ones to decide about first: hidden now or before, and those that read like secrets. */
  listed: RestrictedColumn[] = $derived.by(() => [
    ...this.#kept,
    ...this.#found.filter((column) => column.looksSensitive && !hides(this.#kept, column)),
  ]);

  #matches: RestrictedColumn[] = $derived.by(() => {
    const text = this.search.trim().toLowerCase();
    return this.#found.filter(
      (column) =>
        !hides(this.listed, column) &&
        `${column.table}.${column.column}`.toLowerCase().includes(text),
    );
  });

  /** The other columns that match the search, as many as are shown at once. */
  others: RestrictedColumn[] = $derived.by(() =>
    this.#matches.slice(0, defaults.setup.columnsListedMax),
  );

  /** How many match, shown or not. */
  get matching(): number {
    return this.#matches.length;
  }

  get full(): boolean {
    return this.#host.values.restricted.length >= this.#host.limits.restrictedColumnsMax;
  }

  isHidden(column: RestrictedColumn): boolean {
    return hides(this.#host.values.restricted, column);
  }

  toggle(column: RestrictedColumn): void {
    const { values } = this.#host;
    if (this.isHidden(column)) {
      values.restricted = values.restricted.filter((hidden) => !isSameColumn(hidden, column));
    } else if (!this.full) {
      values.restricted = [...values.restricted, { table: column.table, column: column.column }];
    }
  }

  open(): void {
    this.choosing = true;
  }

  close(): void {
    this.choosing = false;
    this.search = "";
    this.keep();
  }

  /** Lists what is hidden now, also after it is shown again. */
  keep(): void {
    const chosen = this.#host.values.restricted.filter((column) => !hides(this.#kept, column));
    if (chosen.length > 0) this.#kept = [...this.#kept, ...chosen];
  }

  /** Lists only what a form that was just loaded hides. */
  adopt(): void {
    this.#kept = [...this.#host.values.restricted];
    this.#suggestedFor = null;
    this.choosing = false;
    this.search = "";
  }

  /**
   * Hides the likely columns of a database, once. What the person shows again stays shown, until
   * they connect to another one.
   */
  suggest(): void {
    const { tables, endpointKey, values, limits } = this.#host;
    if (tables === null || this.#suggestedFor === endpointKey) return;
    values.restricted = this.#found
      .filter((column) => column.looksSensitive)
      .slice(0, limits.restrictedColumnsMax)
      .map(({ table, column }) => ({ table, column }));
    this.adopt();
    this.#suggestedFor = endpointKey;
  }
}
