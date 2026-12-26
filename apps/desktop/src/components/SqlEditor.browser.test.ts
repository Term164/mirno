import "../app.css";
import { defaults } from "@mirno/contracts";
import { EditorView } from "@codemirror/view";
import { afterEach, beforeEach, expect, it } from "vitest";
import { render } from "vitest-browser-svelte";
import { SqlView } from "@mirno/views";
import { codeFont } from "../lib/code-font.svelte";
import { FocusSignal } from "../lib/focus.svelte";
import SqlEditor from "./SqlEditor.svelte";

const SQL = "SELECT id FROM orders WHERE total >= 100 AND status != 'paid'";

const clean = () => {
  localStorage.clear();
  return codeFont.load();
};
beforeEach(clean);
afterEach(clean);

async function open(): Promise<EditorView> {
  const { container } = await render(SqlEditor, {
    value: SQL,
    dialect: "postgres",
    schema: {},
    label: "SQL",
    focus: new FocusSignal(),
    keys: [],
    onChange: () => {},
    onSelection: () => {},
  });
  const root = container.querySelector(".editor")!.shadowRoot!;
  const view = EditorView.findFromDOM(root.querySelector(".cm-editor")!)!;
  view.focus();
  view.dispatch({ selection: { anchor: SQL.length } });
  return view;
}

it("keeps the cursor behind the last letter when the font or its size changes", async () => {
  const view = await open();
  const cursor = () => view.dom.querySelector(".cm-cursor")!.getBoundingClientRect().left;
  const end = () => {
    const text = document.createRange();
    text.selectNodeContents(view.dom.querySelector(".cm-line")!);
    return text.getBoundingClientRect().right;
  };
  const apart = () => Math.abs(cursor() - end());
  await expect.poll(apart).toBeLessThan(2);
  const before = end();
  codeFont.setSize(Math.max(...defaults.codeFont.sizesPx));
  await expect.poll(end).toBeGreaterThan(before + 50);
  await expect.poll(apart).toBeLessThan(2);
  // Code fonts are often equally wide, so this takes one that is not, at the same height.
  const large = end();
  document.documentElement.style.setProperty("--mirno-font-mono", "Inter");
  await expect.poll(end).toBeLessThan(large - 50);
  await expect.poll(apart).toBeLessThan(2);
});

/** How far each line number is from the top of its line, at worst. */
function numbersOff(view: EditorView): number {
  const tops = (selector: string) =>
    [...view.dom.querySelectorAll(selector)].map((line) => line.getBoundingClientRect().top);
  // The first element of the gutter only gives it its width and is not shown.
  const numbers = tops(".cm-lineNumbers .cm-gutterElement").slice(1);
  const lines = tops(".cm-line");
  expect(numbers).toHaveLength(lines.length);
  return Math.max(...lines.map((top, at) => Math.abs(top - numbers[at]!)));
}

const LINES = "SELECT id\nFROM orders\nWHERE total >= 100\nORDER BY id";

it("keeps each line number beside its line when the size changes", async () => {
  const view = await open();
  view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: LINES } });
  // Taller than its text, as in the window. Its height does not change with the size then.
  view.dom.style.height = "300px";
  for (const size of defaults.codeFont.sizesPx) {
    codeFont.setSize(size);
    await expect.poll(() => numbersOff(view)).toBeLessThan(1);
  }
});

it("keeps them so where SQL is only read", async () => {
  const { container } = await render(SqlView, { sql: LINES, dialect: "postgres" });
  const root = container.querySelector(".host")!.shadowRoot!;
  const view = EditorView.findFromDOM(root.querySelector(".cm-editor")!)!;
  for (const size of defaults.codeFont.sizesPx) {
    codeFont.setSize(size);
    await expect.poll(() => numbersOff(view)).toBeLessThan(1);
  }
});

it("joins symbols only when a person asked for it", async () => {
  const view = await open();
  const ligatures = () => getComputedStyle(view.contentDOM).fontVariantLigatures;
  expect(ligatures()).toBe("none");
  codeFont.setJoinSymbols(true);
  expect(ligatures()).toBe("normal");
});
