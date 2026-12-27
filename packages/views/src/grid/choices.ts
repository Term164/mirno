import { displayCell } from "../format/cell";
import { nextIndex } from "../keys";

/** One value that a person can pick for a cell. `null` is NULL. */
export interface Choice {
  readonly key: string;
  readonly value: string | null;
  /** As the grid shows the value, so NULL and an empty text can be told apart. */
  readonly label: string;
  /** The label stands for a value and is not its text. */
  readonly quiet: boolean;
}

function choiceOf(value: string | null, key: string): Choice {
  const shown = displayCell(
    value === null ? { t: "null" } : { t: "text", v: value, truncated: false, bytes: 0 },
  );
  return { key, value, label: shown.text, quiet: shown.kind !== "text" };
}

/**
 * The values that have `search` in them, in the order of the column and with NULL last. One that
 * starts with it comes before one that only has it somewhere.
 */
export function choicesFor(
  choices: readonly string[],
  canBeNull: boolean,
  search: string,
): Choice[] {
  const all = choices.map((value, i) => choiceOf(value, String(i)));
  if (canBeNull) all.push(choiceOf(null, "null"));
  const wanted = search.toLowerCase();
  if (wanted === "") return all;
  const place = (choice: Choice): number => {
    const at = (choice.value ?? choice.label).toLowerCase().indexOf(wanted);
    return at < 0 ? 2 : Math.min(at, 1);
  };
  return all.filter((choice) => place(choice) < 2).sort((a, b) => place(a) - place(b));
}

/** Where an arrow key goes in a list of `count`, round at the ends. `null` for any other key. */
export function movedTo(current: number, key: string, count: number): number | null {
  if (count === 0 || (key !== "ArrowDown" && key !== "ArrowUp")) return null;
  if (current < 0) return key === "ArrowDown" ? 0 : count - 1;
  return nextIndex(current, key, { count, axis: "vertical", wrap: true });
}
