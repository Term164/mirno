import { toServiceError } from "@mirno/contracts";
import { editedText, type EditedCell } from "@mirno/views";
import { announcer } from "../announce.svelte";
import { listOf } from "../text";
import type { CellEditing } from "./cell-editing.svelte";
import { nextClose, type CloseAction, type CloseEvent, type CloseState } from "./close-lifecycle";
import type { EditorDocument } from "./editor.svelte";
import type { NewRow } from "./new-row.svelte";

/** How a request to close a tab ended. `kept` means the tab stays, and says why. */
export type CloseOutcome = "closed" | "kept" | "ignored";

/** An edited cell, or the name or value of a column of a new row. */
type Typed = EditedCell | string | null;

type Results = ReadonlyMap<number, { cells: Pick<CellEditing, "edits"> }>;

/** The versions of a tab with edited cells, each with how many there are. */
export function editedVersions(results: Results): { version: number; text: string }[] {
  return [...results]
    .filter(([, { cells }]) => cells.edits.count > 0)
    .map(([version, { cells }]) => ({
      version,
      text: editedText(cells.edits.count, cells.edits.rowCount),
    }));
}

/**
 * Whether a query tab may close. Closing stores the text first and keeps the tab while edited cells
 * or a new row are not proposed. Either way the person can drop it by closing again, so a tab always closes.
 */
export class CloseGuard {
  readonly #editor: EditorDocument;
  readonly #results: Results;
  /** Closing saves the text first. When that fails, closing again drops it. */
  state = $state<CloseState>("open");
  /** What kept the tab open, and the sentence that says so. */
  #refusedOver = $state.raw<{ message: string; typed: readonly Typed[] } | null>(null);
  readonly #newRow: Pick<NewRow, "values">;

  constructor(editor: EditorDocument, results: Results, newRow: Pick<NewRow, "values">) {
    this.#editor = editor;
    this.#results = results;
    this.#newRow = newRow;
  }

  advance(event: CloseEvent): CloseAction {
    const step = nextClose(this.state, event);
    this.state = step.state;
    return step.action;
  }

  /** Edited cells and a new row that were not proposed yet. They are kept nowhere but in the tab. */
  #unproposed(): readonly Typed[] {
    const edits = [...this.#results.values()].flatMap(({ cells }) => cells.edits.list());
    return [...edits, ...[...this.#newRow.values].flat()];
  }

  #isAbout(typed: readonly Typed[]): boolean {
    const now = this.#unproposed();
    return now.length === typed.length && now.every((one, at) => one === typed[at]);
  }

  /** Why the last close did not happen, for as long as what was typed is the same. */
  get problem(): string | null {
    const refused = this.#refusedOver;
    return refused && this.#isAbout(refused.typed) ? refused.message : null;
  }

  /** Whether closing was refused before. What was typed since starts this over. */
  hasRefused(): boolean {
    if (this.#refusedOver && this.problem === null) {
      this.#refusedOver = null;
      this.advance("edited");
    }
    return this.state === "refused";
  }

  /**
   * Keeps the tab when closing it would lose something, and says how to drop that. Returns whether
   * nothing would be lost. What was typed is stored first.
   */
  async keepAll(how: string): Promise<boolean> {
    try {
      await this.#editor.flush();
    } catch (error) {
      const message = `${toServiceError(error).message} ${how}`;
      this.#editor.saveError = { code: "INTERNAL", message };
      this.#refuse(message);
      return false;
    }
    const edited = editedVersions(this.#results);
    const parts = edited.map(({ version, text }) => `${text} of version ${version}`);
    if (this.#newRow.values.size > 0) parts.push("a new row");
    if (parts.length === 0) return true;
    const message = `Not proposed yet: ${listOf(parts)}. ${how}`;
    this.#refusedOver = { message, typed: this.#unproposed() };
    this.#refuse(message);
    return false;
  }

  #refuse(message: string): void {
    this.advance("failed");
    announcer.say(message, "assertive");
  }

  /** What would be lost is kept first. When that fails the tab stays, and closing it again drops it. */
  async request(): Promise<CloseOutcome> {
    this.hasRefused();
    const first = this.advance("request");
    if (first === "ignore") return "ignored";
    if (first === "save") {
      if (!(await this.keepAll("Close the tab again to drop this."))) return "kept";
      this.advance("saved");
    }
    return "closed";
  }
}
