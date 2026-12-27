import type { AreaName } from "@mirno/contracts";
import { nameOf, naming, suggestedFor, withNames } from "../map/area-names";
import { REST, type Overview } from "../map/areas";
import { tableKey } from "../sql";
import type { AreaNamesState } from "./area-names.svelte";
import type { ConversationStore } from "./conversation-store.svelte";
import type { MapTab } from "./tabs.svelte";

/** What happened to the names, and the ones to go back to. */
interface Undo {
  readonly text: string;
  readonly before: readonly AreaName[];
}

interface Sources {
  readonly tab: () => MapTab;
  /** The areas on the map as they were worked out, or null while it shows tables. */
  readonly found: () => Overview | null;
  readonly kept: AreaNamesState;
  readonly conversations: Pick<ConversationStore, "answerTo">;
}

/** What the areas of one map are called: by the person, by the agent for now, or by a table. */
export class MapNaming {
  readonly #from: Sources;
  #undo = $state.raw<Undo | null>(null);

  constructor(from: Sources) {
    this.#from = from;
  }

  get tab(): MapTab {
    return this.#from.tab();
  }

  get undo(): Undo | null {
    return this.#undo;
  }

  /** People name the areas of the whole database. The parts of one go by their tables. */
  readonly possible = $derived.by(() => this.tab.area === null && this.#from.found() !== null);

  readonly names = $derived.by(() => this.#from.kept.of(this.tab.connectionId));

  readonly answer = $derived.by(() => this.#from.conversations.answerTo(this.tab.naming.asked));

  /** The areas that nobody has named. */
  readonly unnamed = $derived.by(() =>
    this.possible
      ? (this.#from.found()?.areas ?? []).filter(
          (area) => area.key !== REST && nameOf(area, this.names) === null,
        )
      : [],
  );

  /** What an agent calls those. The map shows it until the person decides. */
  readonly suggested = $derived.by(() => {
    const { offered, refused } = this.tab;
    const part = this.answer?.parts.findLast((candidate) => candidate.kind === "areaNames");
    const given = offered ?? part?.names ?? [];
    const open = this.unnamed.filter((area) => !refused.includes(area.key));
    return suggestedFor(open, given);
  });

  /** The areas whose name is one of those. A suggestion is given to the table an area goes by. */
  readonly suggestedKeys = $derived.by(
    () => new Set(this.suggested.map(({ table }) => tableKey(table))),
  );

  /** The areas as they are called now. */
  readonly overview = $derived.by(() => {
    const found = this.#from.found();
    return found && this.possible ? withNames(found, [...this.names, ...this.suggested]) : found;
  });

  /** Without a text, the area goes by its table again. */
  rename(key: string, text: string): void {
    const area = this.#from.found()?.areas.find((candidate) => candidate.key === key);
    if (!area) return;
    this.#undo = null;
    if (text.trim() === "" && this.suggestedKeys.has(key)) {
      this.tab.refused = [...this.tab.refused, key];
      return;
    }
    void this.#from.kept.give(this.tab.connectionId, naming(area, this.names, text));
  }

  async use(): Promise<void> {
    const { names: before, suggested, tab } = this;
    const count = suggested.length;
    // Known before the names are, so that nothing else shows for a moment in between.
    this.#undo = {
      text: count === 1 ? "The name is in use." : `${count} names are in use.`,
      before,
    };
    if (await this.#from.kept.give(tab.connectionId, suggested)) tab.clearNames();
    else this.#undo = null;
  }

  async clearAll(): Promise<void> {
    const before = this.names;
    if (!(await this.#from.kept.restore(this.tab.connectionId, []))) return;
    this.#undo = { text: "The areas go by their tables again.", before };
  }

  async takeBack(): Promise<void> {
    if (!this.#undo) return;
    if (await this.#from.kept.restore(this.tab.connectionId, this.#undo.before)) this.#undo = null;
  }

  forget(): void {
    this.#undo = null;
  }
}
