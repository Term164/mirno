import { formatCount, signedNumber } from "../format/cell";
import type { NumberModel } from "./model";
import { Refusal, readings, type ChartInput } from "./read";
import { wordsOf } from "./words";

/** Every digit as the database wrote it, in groups of three so that a long number can be read. */
function grouped(text: string): string {
  const [whole = ""] = /^\D*\d*/.exec(text) ?? [];
  return whole.replace(/\B(?=(\d{3})+$)/g, ",") + text.slice(whole.length);
}

/** One value, large. */
export function oneNumber(input: ChartInput): NumberModel {
  if (input.rows.length !== 1) {
    throw new Refusal(
      `A single number needs a result with one row. This one has ${formatCount(input.rows.length)}. Add up in the query, then show it.`,
    );
  }
  const [only] = readings(input);
  const value = grouped(signedNumber(only?.raw ?? ""));
  const words = wordsOf(input);
  return {
    ...words,
    type: "number",
    value,
    summary: `${words.measure}: ${value}.`,
    table: { headers: [words.yName], rows: [[value]] },
  };
}
