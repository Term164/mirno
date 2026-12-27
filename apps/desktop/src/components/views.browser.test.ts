import { MirnoError, type Cell, type ChangePlan, type ResultColumn } from "@mirno/contracts";
import {
  CellEdits,
  CellInspector,
  ChangeReviewCard,
  GeneratedRows,
  ResultGrid,
  SqlView,
  TargetBadge,
} from "@mirno/views";
import type { ComponentProps } from "svelte";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";

const columns: ResultColumn[] = [
  { id: "id", name: "id", type: "int", databaseType: "INTEGER" },
  { id: "note", name: "note", type: "text", databaseType: "TEXT" },
];
const make = (i: number): Cell[] => [
  { t: "int", v: String(i + 1) },
  i % 3 === 0
    ? { t: "null" }
    : i % 3 === 1
      ? { t: "text", v: "", truncated: false, bytes: 0 }
      : { t: "text", v: `row\t${i}`, truncated: false, bytes: 6 },
];

describe("TargetBadge", () => {
  it("states environment and permission in words, not colour alone", async () => {
    render(TargetBadge, { environment: "production", permission: "readOnly" });
    await expect.element(page.getByText("Production")).toBeVisible();
    await expect.element(page.getByText("Read only")).toBeVisible();
  });

  it("separates environment from permission", async () => {
    render(TargetBadge, { environment: "local", permission: "reviewChanges" });
    await expect.element(page.getByText("Local")).toBeVisible();
    await expect.element(page.getByText("Review changes")).toBeVisible();
  });

  it("says only where on a record of what happened, and keeps the day of a dump", async () => {
    const receipt = await render(TargetBadge, {
      environment: "production",
      permission: "readOnly",
      whereOnly: true,
    });
    await expect.element(receipt.getByText("Production")).toBeVisible();
    await expect.element(receipt.getByText("Read only")).not.toBeInTheDocument();
    await receipt.unmount();
    const dump = await render(TargetBadge, {
      environment: "productionDump",
      permission: "reviewChanges",
      snapshotAt: "2026-12-18T02:00:00Z",
      whereOnly: true,
    });
    await expect.element(dump.getByText("18 Dec snapshot")).toBeVisible();
  });
});

describe("ChangeReviewCard", () => {
  const long = (letter: string) => `${letter.repeat(300)}  end-${letter}`;
  const value = (v: string, truncated = false): Cell => ({ t: "text", v, truncated, bytes: 9000 });
  const plan = {
    action: "update",
    table: { schema: "main", name: "accounts" },
    sql: "UPDATE accounts SET note = ? WHERE id = ?",
    keyColumns: ["id"],
    changedColumns: ["note"],
    rows: [
      {
        key: [{ column: "id", value: { t: "int", v: "6" } }],
        before: [{ column: "note", value: value(long("c")) }],
        after: [{ column: "note", value: value(long("p"), true) }],
      },
    ],
    filledIn: [],
    warnings: [],
  } as unknown as ChangePlan;

  it("shows long values whole and says when one is cut short", async () => {
    const screen = await render(ChangeReviewCard, {
      projectName: "Lumen",
      environment: "production",
      connectionName: "Production",
      endpoint: "lumen.sqlite",
      server: "SQLite 3",
      database: "lumen_production",
      dialect: "sqlite",
      plan,
      recovery: { kind: "none", reason: "Test." },
      secondsRemaining: null,
      waiting: false,
      onAsk: () => undefined,
      onCancel: () => undefined,
    });
    await screen.getByRole("button", { name: "View SQL" }).click();
    const cells = [...screen.container.querySelectorAll<HTMLElement>("th, td")];
    expect(cells.length).toBe(6);
    const card = screen.container.querySelector<HTMLElement>("section")!.getBoundingClientRect();
    for (const cell of cells) {
      expect(cell.scrollWidth, cell.textContent).toBeLessThanOrEqual(cell.clientWidth + 1);
      expect(cell.getBoundingClientRect().right).toBeLessThanOrEqual(card.right);
      expect(["pre-wrap", "break-spaces"]).toContain(getComputedStyle(cell).whiteSpace);
    }
    expect(screen.getByText(/^Truncated\. Showing the first part/).elements()).toHaveLength(1);
  });
});

describe("ResultGrid clipboard", () => {
  const sheetColumns: ResultColumn[] = [
    { id: "name", name: "name", type: "text", databaseType: "TEXT" },
    { id: "gain", name: "gain", type: "int", databaseType: "INTEGER" },
  ];
  const sheetRow = (text: string, gain: string): Cell[] => [
    { t: "text", v: text, truncated: false, bytes: text.length },
    { t: "int", v: gain },
  ];

  async function copied(rows: Cell[][]): Promise<{ text: string; notice: string }> {
    const screen = await render(ResultGrid, {
      columns: sheetColumns,
      source: new GeneratedRows(rows.length, (i) => rows[i] as Cell[]),
      label: "Sheet rows",
    });
    const grid = screen.getByRole("grid");
    await grid.click();
    await userEvent.keyboard("{Control>}a{/Control}");
    const data = new DataTransfer();
    grid
      .element()
      .dispatchEvent(
        new ClipboardEvent("copy", { clipboardData: data, bubbles: true, cancelable: true }),
      );
    await vi.waitFor(() =>
      expect(
        [...document.querySelectorAll("[role=status]")].some((n) => /^Copied /.test(n.textContent)),
      ).toBe(true),
    );
    const notice = [...document.querySelectorAll("[role=status]")]
      .map((n) => n.textContent)
      .join(" ");
    return { text: data.getData("text/plain"), notice };
  }

  it("copies exact text and says so when a spreadsheet could run it as a formula", async () => {
    const result = await copied([sheetRow("=1+1", "-3"), sheetRow("plain", "5")]);
    expect(result.text).toBe("=1+1\t-3\nplain\t5");
    expect(result.notice).toMatch(/spreadsheet may run it as a formula/);
    expect(result.notice).toMatch(/Copy selection for spreadsheets/);
  });

  it("stays quiet when only typed numbers are negative", async () => {
    const result = await copied([sheetRow("plain", "-3"), sheetRow("other", "5")]);
    expect(result.text).toBe("plain\t-3\nother\t5");
    expect(result.notice).not.toMatch(/formula/);
  });

  it("copies the whole table, prefixes risky text and leaves numbers alone", async () => {
    const written: string[] = [];
    const original = navigator.clipboard.writeText.bind(navigator.clipboard);
    Object.defineProperty(navigator.clipboard, "writeText", {
      configurable: true,
      value: async (text: string) => void written.push(text),
    });
    try {
      const rows = [sheetRow("=1+1", "-3"), sheetRow("@home", "5")];
      const screen = await render(ResultGrid, {
        columns: sheetColumns,
        source: new GeneratedRows(rows.length, (i) => rows[i] as Cell[]),
        label: "Sheet rows",
      });
      // No Export where the page cannot save a file.
      expect(screen.getByRole("button", { name: "Export" }).elements()).toHaveLength(0);
      await screen.getByRole("button", { name: "Copy table" }).click();
      await vi.waitFor(() => expect(written).toHaveLength(1));
      expect(written).toEqual(["name\tgain\n'=1+1\t-3\n'@home\t5"]);
    } finally {
      Object.defineProperty(navigator.clipboard, "writeText", {
        configurable: true,
        value: original,
      });
    }
  });
});

describe("ResultGrid size", () => {
  // The layer is as large as the last measurement, rounded to whole pixels. If it could overflow,
  // scrollbars would come and go for ever in a pane that is a part of a pixel smaller.
  it("scrolls only for its rows and columns, never for the layer it draws on", async () => {
    const screen = await render(ResultGrid, {
      columns,
      source: new GeneratedRows(1, make),
      label: "One row",
    });
    screen.container.style.cssText = "display: grid; width: 640.4px; height: 289.6px";
    const scroller = screen.container.querySelector<HTMLElement>(".scroller")!;
    const layer = scroller.querySelector<HTMLElement>(".layer")!;
    await expect.poll(() => layer.offsetHeight).toBe(scroller.clientHeight);
    expect(layer.offsetWidth).toBe(scroller.clientWidth);
    layer.style.width = "2000px";
    layer.style.height = "2000px";
    expect(scroller.scrollHeight).toBe(scroller.clientHeight);
    expect(scroller.scrollWidth).toBe(scroller.clientWidth);
  });
});

describe("ResultGrid export", () => {
  // The theme says which layer a menu is on. All of it would also give the page the window's height.
  beforeAll(() => document.documentElement.style.setProperty("--mirno-z-float", "1"));
  afterAll(() => document.documentElement.style.removeProperty("--mirno-z-float"));

  const rows: Cell[][] = [[{ t: "int", v: "1" }], [{ t: "int", v: "2" }]];
  const grid = (save: ComponentProps<typeof ResultGrid>["save"], more = {}) =>
    render(ResultGrid, {
      columns: [{ id: "n", name: "n", type: "int", databaseType: "INTEGER" }],
      source: new GeneratedRows(rows.length, (i) => rows[i] as Cell[]),
      label: "Numbers",
      save,
      ...more,
    });
  const choose = async (name: string) => {
    await page.getByRole("button", { name: "Export" }).click();
    await page.getByRole("menuitem", { name }).click();
  };

  it("asks for the format, says what was saved and what the file does not hold", async () => {
    const asked: string[] = [];
    await grid(
      async (format) => {
        asked.push(format);
        return { name: "numbers.json", rows: 2, notWhole: 1 };
      },
      { truncated: "rowLimit" },
    );
    await choose("Save as JSON…");
    await expect
      .element(page.getByText("Saved 2 rows as numbers.json", { exact: true }))
      .toBeVisible();
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent(
        "The file has the rows shown here. The query has more. 1 value is not whole in the file: very long text is cut, and binary values are only described.",
      );
    expect(asked).toEqual(["json"]);
    await expect.element(page.getByRole("button", { name: "Export" })).toHaveFocus();
  });

  it("says nothing when the person closed the dialog, and why when it failed", async () => {
    const answers = [
      () => Promise.resolve(null),
      () =>
        Promise.reject(
          new MirnoError({ code: "INVALID_REQUEST", message: "Mirno may not write there." }),
        ),
    ];
    await grid(() => answers.shift()!());
    await choose("Save as CSV…");
    await expect.element(page.getByRole("button", { name: "Export" })).toBeEnabled();
    expect(page.getByRole("alert").elements()).toHaveLength(0);
    await choose("Save as CSV…");
    await expect.element(page.getByRole("alert")).toHaveTextContent("Mirno may not write there.");
  });

  it("waits until every row is there, and closes its menu with a second press", async () => {
    const screen = await grid(() => Promise.resolve(null), { unfinished: true });
    const button = page.getByRole("button", { name: "Export" });
    await expect.element(button).toBeDisabled();
    await screen.rerender({ unfinished: false });
    await button.click();
    await expect.element(page.getByRole("menu", { name: "Export" })).toBeVisible();
    await button.click();
    expect(page.getByRole("menu").elements()).toHaveLength(0);
  });
});

describe("ResultGrid", () => {
  it("shows spoofing characters in names and values as escapes", async () => {
    const spoofed: ResultColumn[] = [
      { id: "a", name: "na\u202eme", type: "text", databaseType: "TEXT" },
    ];
    const screen = await render(ResultGrid, {
      columns: spoofed,
      source: new GeneratedRows(1, () => [
        { t: "text", v: "gpj\u202e.exe", truncated: false, bytes: 8 },
      ]),
      label: "Spoofed rows",
    });
    await expect.element(screen.getByRole("grid")).toBeVisible();
    const grid = screen.getByRole("grid").element();
    await expect.poll(() => grid.querySelector(".hname")?.textContent).toBe("na\\u{202e}me");
    await expect
      .poll(() => grid.querySelector("[role=gridcell]")?.textContent?.trim())
      .toBe("gpj\\u{202e}.exe");
  });

  it("exposes the full row and column counts to assistive technology and renders only a window", async () => {
    const screen = await render(ResultGrid, {
      columns,
      source: new GeneratedRows(1_000_000, make),
      label: "Test rows",
    });
    const grid = screen.getByRole("grid");
    await expect.element(grid).toHaveAttribute("aria-rowcount", "1000001");
    await expect.element(grid).toHaveAttribute("aria-colcount", "2");
    const rows = document.querySelectorAll("[role=row]").length;
    expect(rows).toBeGreaterThan(5);
    expect(rows).toBeLessThan(120);
  });

  it("moves with the keyboard and keeps NULL distinct from an empty string", async () => {
    const screen = await render(ResultGrid, {
      columns,
      source: new GeneratedRows(50, make),
      label: "Test rows",
    });
    await screen.getByRole("grid").click();
    await userEvent.keyboard("{Control>}{Home}{/Control}");
    await expect.element(page.getByText("NULL").first()).toBeVisible();
    await userEvent.keyboard("{ArrowDown}{ArrowRight}");
    const active = document.getElementById(
      screen.getByRole("grid").element().getAttribute("aria-activedescendant") ?? "",
    );
    // An empty string is shown as two quotes, so it can never be confused with NULL.
    expect(active?.textContent?.trim()).toBe('""');
  });
});

describe("ResultGrid editing", () => {
  const people: ResultColumn[] = [
    { id: "id", name: "id", type: "int", databaseType: "INTEGER" },
    { id: "note", name: "note", type: "text", databaseType: "TEXT" },
  ];
  const rows = () =>
    new GeneratedRows(40, (i) => [
      { t: "int", v: String(i + 1) },
      i === 0 ? { t: "null" } : { t: "text", v: `note ${i + 1}`, truncated: false, bytes: 6 },
    ]);

  async function editable(choices: string[] = []) {
    const edits = new CellEdits();
    const screen = await render(ResultGrid, {
      columns: people,
      source: rows(),
      label: "People",
      editing: {
        edits,
        rules: {
          kind: "editable",
          rows: { kind: "refused", reason: "Rows stay in this table." },
          table: { schema: "main", name: "people" },
          columns: [
            { columnId: "id", nullable: false, readOnly: "This is the key.", choices: [] },
            { columnId: "note", nullable: true, readOnly: null, choices },
          ],
        },
      },
    });
    await screen.getByRole("grid").click({ position: { x: 5, y: 5 } });
    await userEvent.keyboard("{Control>}{Home}{/Control}{ArrowRight}");
    const cell = (name: string | RegExp) => screen.getByRole("gridcell", { name });
    return { edits, screen, cell, field: screen.getByRole("textbox", { name: "New value" }) };
  }

  it("edits with the keyboard, marks the cell in words and returns to the grid", async () => {
    const { edits, screen, cell, field } = await editable();
    await userEvent.keyboard("{ArrowDown}{F2}");
    await expect.element(field).toHaveFocus();
    await userEvent.keyboard("first{Shift>}{Enter}{/Shift}second{Enter}");
    expect(edits.list()).toEqual([{ row: 1, col: 1, value: "first\nsecond" }]);
    await expect.element(cell(/edited, was note 2/)).toBeVisible();
    await expect.element(screen.getByRole("grid")).toHaveFocus();
  });

  it("offers the values of a column that has a list, and finds one by typing", async () => {
    const { edits, screen, cell } = await editable(["note 2", "open", "on hold", ""]);
    const field = screen.getByRole("combobox", { name: "New value" });
    const list = screen.getByRole("listbox", { name: "Values" });
    const options = () =>
      list
        .getByRole("option")
        .elements()
        .map((e) => e.textContent?.trim());
    await userEvent.keyboard("{ArrowDown}{F2}");
    await expect.element(field).toHaveFocus();
    expect(options()).toEqual(["note 2 now", "open", "on hold", '""', "NULL"]);
    await userEvent.keyboard("{ArrowDown}{Enter}");
    expect(edits.list()).toEqual([{ row: 1, col: 1, value: "open" }]);
    await expect.element(screen.getByRole("grid")).toHaveFocus();
    await userEvent.keyboard("{ArrowDown}{F2}hold");
    expect(options()).toEqual(["on hold"]);
    await userEvent.keyboard("{Enter}");
    expect(edits.at(2, 1)?.value).toBe("on hold");
    await cell("note 4").dblClick();
    await list.getByRole("option", { name: "NULL" }).click();
    expect(edits.at(3, 1)?.value).toBeNull();
  });

  it("keeps nothing that is not on the list, and says so", async () => {
    const { edits, screen, cell } = await editable(["open", "closed"]);
    const field = screen.getByRole("combobox", { name: "New value" });
    await userEvent.keyboard("{ArrowDown}{F2}other{Enter}");
    await expect.element(screen.getByText(/No value matches/)).toBeVisible();
    await expect.element(field).toHaveFocus();
    await cell("note 5").click();
    await expect.element(field).not.toBeInTheDocument();
    expect(edits.count).toBe(0);
    // Typed in full, it is kept like any other text when the person goes on.
    await cell("note 3").dblClick();
    await userEvent.keyboard("closed");
    expect(edits.count).toBe(0);
    await cell("note 10").click();
    expect(edits.list()).toEqual([{ row: 2, col: 1, value: "closed" }]);
  });

  it("opens the list from the arrow of the cell in use, and Escape keeps the value", async () => {
    const { edits, screen, cell } = await editable(["open"]);
    await cell("note 2").click();
    const arrow = screen.container.querySelector("[data-choose]");
    expect(arrow).not.toBeNull();
    await userEvent.click(arrow!);
    const field = screen.getByRole("combobox", { name: "New value" });
    await expect.element(field).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect.element(field).not.toBeInTheDocument();
    expect(edits.count).toBe(0);
  });

  it("draws its focus frame over the header and the rows", async () => {
    const { screen, field } = await editable();
    await userEvent.keyboard("{ArrowDown}{F2}");
    await expect.element(field).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect.element(screen.getByRole("grid")).toHaveFocus();
    const grid = screen.getByRole("grid").element();
    const frame = getComputedStyle(grid, "::after");
    expect(frame.content).toBe('""');
    const inside = [...grid.querySelectorAll("*")].map((e) => Number(getComputedStyle(e).zIndex));
    const highest = Math.max(...inside.filter((z) => !Number.isNaN(z)));
    expect(Number(frame.zIndex)).toBeGreaterThan(highest);
  });

  it("cancels with Escape, and leaving an untouched NULL keeps it NULL", async () => {
    const { edits, field } = await editable();
    await userEvent.keyboard("{F2}typed{Escape}");
    await expect.element(field).not.toBeInTheDocument();
    await userEvent.keyboard("{F2}{Enter}");
    expect(edits.count).toBe(0);
  });

  it("sets NULL and an empty text only when asked, and undoes an edit", async () => {
    const { edits, screen, cell } = await editable();
    await userEvent.keyboard("{F2}");
    await screen.getByRole("button", { name: "Set to empty text" }).click();
    expect(edits.at(0, 1)?.value).toBe("");
    await cell("note 3").dblClick();
    await screen.getByRole("button", { name: "Set to NULL" }).click();
    expect(edits.at(2, 1)?.value).toBeNull();
    await cell(/edited, was note 3/).dblClick();
    await screen.getByRole("button", { name: "Undo edit" }).click();
    expect(edits.count).toBe(1);
  });

  it("keeps what was typed when the person clicks another cell", async () => {
    const { edits, cell } = await editable();
    await userEvent.keyboard("{F2}typed");
    await cell("note 4").click();
    expect(edits.list()).toEqual([{ row: 0, col: 1, value: "typed" }]);
  });

  it("says why a cell cannot be edited, in view and aloud, until the person moves on", async () => {
    const { screen, field } = await editable();
    const inView = () => screen.container.querySelector(".refusal")?.textContent;
    await userEvent.keyboard("{ArrowLeft}{F2}");
    await expect.poll(inView).toBe("This is the key.");
    await expect.element(screen.getByRole("status")).toHaveTextContent("This is the key.");
    await expect.element(field).not.toBeInTheDocument();
    await userEvent.keyboard("{ArrowRight}");
    await expect.poll(inView).toBeUndefined();
  });

  it("sorts and filters what is shown, and an edit does not move its own row", async () => {
    const { screen, cell } = await editable();
    await userEvent.keyboard("{ArrowDown}{F2}zebra{Enter}");
    await expect.element(cell(/^zebra/)).toHaveAttribute("aria-selected", "true");
    const filter = screen.getByRole("searchbox", { name: "Filter loaded rows" });
    await filter.fill("zebra");
    await expect.element(cell("note 3")).not.toBeInTheDocument();
    await expect.element(cell(/^zebra/)).toBeVisible();
    await cell(/^zebra/).dblClick();
    await userEvent.keyboard("horse{Enter}");
    await expect.element(cell(/^horse/)).toBeVisible();
  });

  it("stays open when the hint is clicked, and keeps the text when its row is scrolled away", async () => {
    const { edits, screen, field } = await editable();
    await userEvent.keyboard("{F2}typed");
    await screen.getByText(/Enter keeps the edit/).click();
    await expect.element(field).toHaveFocus();
    screen.container.querySelector(".scroller")!.scrollTop = 900;
    await expect.element(field).not.toBeInTheDocument();
    expect(edits.list()).toEqual([{ row: 0, col: 1, value: "typed" }]);
  });

  it("shows a selected cell as selected, also when it is edited", async () => {
    const { cell } = await editable();
    await userEvent.keyboard("{F2}typed{Enter}{Shift>}{ArrowDown}{/Shift}");
    const fill = (name: string | RegExp) => getComputedStyle(cell(name).element()).backgroundColor;
    await expect.element(cell("note 2")).toHaveAttribute("aria-selected", "true");
    expect(fill(/^typed/)).toBe(fill("note 2"));
  });

  it("edits the row a person sees, also when the rows are sorted", async () => {
    const { edits } = await editable();
    await userEvent.keyboard("{ArrowLeft}{Alt>}{ArrowDown}{/Alt}");
    await userEvent.keyboard("{Control>}{Home}{/Control}{ArrowRight}{F2}last{Enter}");
    expect(edits.list()).toEqual([{ row: 39, col: 1, value: "last" }]);
  });
});

describe("ResultGrid toolbar and cell menu", () => {
  async function withClipboard<T>(work: (written: string[]) => Promise<T>): Promise<T> {
    const written: string[] = [];
    const original = navigator.clipboard.writeText.bind(navigator.clipboard);
    Object.defineProperty(navigator.clipboard, "writeText", {
      configurable: true,
      value: async (text: string) => void written.push(text),
    });
    try {
      return await work(written);
    } finally {
      Object.defineProperty(navigator.clipboard, "writeText", {
        configurable: true,
        value: original,
      });
    }
  }

  const mount = () =>
    render(ResultGrid, {
      columns,
      source: new GeneratedRows(30, make),
      label: "Menu rows",
    });

  it("counts what a filter kept, and keeps one height when a sort is added", async () => {
    const screen = await mount();
    const toolbar = screen.getByRole("group", { name: /Loaded rows/ });
    // All rows are here, which needs no words.
    expect(toolbar.element().textContent).not.toMatch(/30 rows/);
    const height = toolbar.element().getBoundingClientRect().height;
    await screen.getByRole("button", { name: /note/ }).click();
    await expect.element(toolbar.getByRole("button", { name: /Clear sort/ })).toBeVisible();
    expect(toolbar.element().getBoundingClientRect().height).toBe(height);
    await toolbar.getByRole("searchbox").fill("row");
    await expect.element(toolbar.getByText("10 of 30 loaded rows")).toBeVisible();
  });

  it("shows the type of each column under its name", async () => {
    const screen = await mount();
    const header = screen.getByRole("columnheader", { name: /note/ });
    await expect.element(header.getByText("TEXT")).toBeVisible();
  });

  it("copies a value or a row from the menu of a cell and says so in view", async () => {
    await withClipboard(async (written) => {
      const screen = await mount();
      const cell = screen.getByRole("gridcell", { name: "3", exact: true });
      await cell.click({ button: "right" });
      const menu = screen.getByRole("menu", { name: "Cell" });
      await menu.getByRole("menuitem", { name: "Copy value" }).click();
      await vi.waitFor(() => expect(written).toEqual(["3"]));
      await expect.element(screen.getByText("Copied 1 value")).toBeVisible();
      await expect.element(menu).not.toBeInTheDocument();

      await cell.click({ button: "right" });
      await screen.getByRole("menuitem", { name: "Copy row with headers" }).click();
      await vi.waitFor(() => expect(written).toHaveLength(2));
      expect(written[1]).toBe('id\tnote\n3\t"row\t2"');
    });
  });

  it("opens the same menu with the keyboard and closes it with Escape", async () => {
    const screen = await mount();
    await screen.getByRole("gridcell", { name: "1", exact: true }).click();
    await userEvent.keyboard("{Shift>}{F10}{/Shift}");
    const menu = screen.getByRole("menu", { name: "Cell" });
    await expect.element(menu).toBeVisible();
    await expect.poll(() => document.activeElement?.textContent?.trim()).toBe("Copy value");
    await userEvent.keyboard("{Escape}");
    await expect.element(menu).not.toBeInTheDocument();
    await expect.poll(() => document.activeElement).toBe(screen.getByRole("grid").element());
  });
});

describe("ResultGrid selection", () => {
  const animals = (i: number): Cell[] => {
    const name = i % 10 === 0 ? `zebra ${i}` : `horse ${i}`;
    return [
      { t: "int", v: String(i) },
      { t: "text", v: name, truncated: false, bytes: name.length },
    ];
  };

  async function selected() {
    const deleted: (readonly number[])[] = [];
    const screen = await render(ResultGrid, {
      columns,
      source: new GeneratedRows(40, animals),
      label: "Animals",
      editing: {
        edits: new CellEdits(),
        onDelete: (rows) => deleted.push(rows),
        rules: {
          kind: "editable",
          rows: { kind: "allowed", columns: [] },
          table: { schema: "main", name: "animals" },
          columns: [],
        },
      },
    });
    const cell = (name: string) => screen.getByRole("gridcell", { name, exact: true });
    await cell("horse 1").click();
    await userEvent.keyboard("{Shift>}{ArrowDown}{ArrowDown}{/Shift}");
    await expect.element(cell("horse 3")).toHaveAttribute("aria-selected", "true");
    const picked = () =>
      screen.getByRole("grid").element().querySelectorAll('[role="gridcell"][aria-selected="true"]')
        .length;
    const remove = async (name: string) => {
      await cell(name).click({ button: "right" });
      await page.getByRole("menuitem", { name: /^Delete/ }).click();
      return deleted.at(-1);
    };
    return { screen, cell, picked, remove };
  }

  it("ends when a filter puts other rows in its place, so only a picked row is deleted", async () => {
    const { screen, cell, picked, remove } = await selected();
    await screen.getByRole("searchbox", { name: "Filter loaded rows" }).fill("zebra");
    await expect.element(cell("horse 1")).not.toBeInTheDocument();
    expect(picked()).toBe(0);
    expect(await remove("zebra 20")).toEqual([20]);
  });

  it("ends when a sort is cleared", async () => {
    const { screen, cell, picked } = await selected();
    await userEvent.keyboard("{Alt>}{ArrowDown}{/Alt}");
    expect(picked()).toBe(0);
    await cell("zebra 30").click();
    expect(picked()).toBe(1);
    await screen.getByRole("button", { name: /Clear sort/ }).click();
    await expect.poll(picked).toBe(0);
  });

  it("stays when a filter leaves every row where it was", async () => {
    const { screen, picked, remove } = await selected();
    await screen.getByRole("searchbox", { name: "Filter loaded rows" }).fill("e");
    await expect.element(screen.getByText(/40 of 40/).first()).toBeVisible();
    expect(picked()).toBe(3);
    expect(await remove("horse 2")).toEqual([1, 2, 3]);
  });
});

describe("ResultGrid that gets smaller", () => {
  const mount = async (height: number) => {
    const screen = await render(ResultGrid, {
      columns,
      source: new GeneratedRows(60, make),
      label: "Sized rows",
    });
    const box = screen.container as HTMLElement;
    box.style.cssText = `display:flex;flex-direction:column;height:${height}px`;
    const scroller = (): HTMLElement =>
      screen.getByRole("grid").element().querySelector<HTMLElement>(".scroller") as HTMLElement;
    return { screen, box, scroller };
  };
  const inside = (cell: Element, frame: Element): boolean => {
    const a = cell.getBoundingClientRect();
    const b = frame.getBoundingClientRect();
    return a.top >= b.top - 1 && a.bottom <= b.bottom + 1;
  };

  it("keeps the cell in use in view when the inspector opens under it", async () => {
    const { screen, scroller } = await mount(520);
    const grid = screen.getByRole("grid");
    const cells = (): HTMLElement[] => [
      ...grid.element().querySelectorAll<HTMLElement>('[role="gridcell"]'),
    ];
    await expect.poll(() => cells().length).toBeGreaterThan(10);
    const shown = cells().filter(
      (cell) => /^\d+$/.test(cell.textContent?.trim() ?? "") && inside(cell, scroller()),
    );
    const last = shown[shown.length - 1]!;
    const name = last.textContent?.trim() ?? "";
    await userEvent.click(last);
    await userEvent.keyboard("{Enter}");
    await expect
      .element(screen.getByRole("complementary", { name: "Value inspector" }))
      .toBeVisible();
    await expect
      .poll(() => {
        const cell = cells().find((each) => each.textContent?.trim() === name);
        return cell !== undefined && inside(cell, scroller());
      })
      .toBe(true);
  });

  it("keeps the row in view when its column is wider than the grid", async () => {
    const { screen, box, scroller } = await mount(520);
    box.style.width = "150px";
    const cells = (): HTMLElement[] => [
      ...screen.getByRole("grid").element().querySelectorAll<HTMLElement>('[role="gridcell"]'),
    ];
    await expect.poll(() => scroller().clientWidth).toBeLessThan(200);
    const shown = cells().filter(
      (cell) => /^\d+$/.test(cell.textContent?.trim() ?? "") && inside(cell, scroller()),
    );
    const last = shown[shown.length - 1]!;
    const name = last.textContent?.trim() ?? "";
    await userEvent.click(last);
    await userEvent.keyboard("{ArrowRight}");
    box.style.height = "260px";
    await expect
      .poll(() => {
        const cell = cells().find((each) => each.textContent?.trim() === name);
        return cell !== undefined && inside(cell, scroller());
      })
      .toBe(true);
  });

  it("does not move the rows when the cell is still in view", async () => {
    const { screen, box, scroller } = await mount(520);
    await screen.getByRole("gridcell", { name: "2", exact: true }).click();
    const before = scroller().clientHeight;
    box.style.height = "360px";
    await expect.poll(() => scroller().clientHeight).toBeLessThan(before);
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    expect(scroller().scrollTop).toBe(0);
  });
});

describe("CellInspector", () => {
  const column: ResultColumn = { id: "doc", name: "doc", type: "text", databaseType: "TEXT" };
  const text = (v: string, truncated = false): Cell => ({ t: "text", v, truncated, bytes: 9000 });
  const base = { column, row: 1, onClose: () => undefined };

  it("indents text that is JSON and copies it as stored", async () => {
    const written: string[] = [];
    const original = navigator.clipboard.writeText.bind(navigator.clipboard);
    Object.defineProperty(navigator.clipboard, "writeText", {
      configurable: true,
      value: async (value: string) => void written.push(value),
    });
    try {
      const screen = await render(CellInspector, { ...base, cell: text('{"a":1,"b":[2]}') });
      const value = screen.getByRole("textbox", { name: "Value" });
      await expect
        .poll(() => (value.element() as HTMLTextAreaElement).value)
        .toContain('\n  "a": 1');
      await screen.getByRole("button", { name: "Copy" }).click();
      await vi.waitFor(() => expect(written).toEqual(['{"a":1,"b":[2]}']));
      await expect.element(screen.getByRole("button", { name: "Copied" })).toBeVisible();
    } finally {
      Object.defineProperty(navigator.clipboard, "writeText", {
        configurable: true,
        value: original,
      });
    }
  });

  it("says a preview is a preview, and offers no loading when it cannot load", async () => {
    const screen = await render(CellInspector, { ...base, cell: text("start", true) });
    await expect.element(screen.getByText(/Preview only/)).toBeVisible();
    await expect.element(screen.getByRole("button", { name: "Copy preview" })).toBeVisible();
    await expect
      .element(screen.getByRole("button", { name: "Load full value" }))
      .not.toBeInTheDocument();
  });

  it("loads the full value, shows it and then copies all of it", async () => {
    let release: (value: string) => void = () => undefined;
    const loadFull = () => new Promise<string>((resolve) => (release = resolve));
    const screen = await render(CellInspector, { ...base, cell: text("start", true), loadFull });
    await screen.getByRole("button", { name: "Load full value" }).click();
    await expect
      .element(screen.getByRole("button", { name: "Loading the full value" }))
      .toBeDisabled();
    release("start and the rest");
    const value = screen.getByRole("textbox", { name: "Value" });
    await expect
      .poll(() => (value.element() as HTMLTextAreaElement).value)
      .toBe("start and the rest");
    await expect.element(screen.getByText(/The full value, /)).toBeVisible();
    await expect.element(screen.getByRole("button", { name: "Copy", exact: true })).toBeVisible();
    await expect
      .element(screen.getByRole("button", { name: "Load full value" }))
      .not.toBeInTheDocument();
  });

  it("says in words why the full value did not load and lets the person try again", async () => {
    let calls = 0;
    const loadFull = async (): Promise<string> => {
      calls += 1;
      if (calls === 1) throw { code: "RESULT_EXPIRED", message: "These results expired." };
      return "whole";
    };
    const screen = await render(CellInspector, { ...base, cell: text("start", true), loadFull });
    await screen.getByRole("button", { name: "Load full value" }).click();
    await expect
      .poll(() => screen.getByRole("alert").element().textContent)
      .toContain("These results expired.");
    await screen.getByRole("button", { name: "Try again" }).click();
    const value = screen.getByRole("textbox", { name: "Value" });
    await expect.poll(() => (value.element() as HTMLTextAreaElement).value).toBe("whole");
  });
});

describe("SqlView under a strict style policy", () => {
  it("styles itself with adopted style sheets inside a shadow root, never a style element", async () => {
    const before = document.querySelectorAll("style").length;
    const screen = await render(SqlView, { sql: "SELECT 1;", dialect: "sqlite", label: "SQL" });
    await expect
      .element(screen.getByText("SELECT"))
      .toBeInTheDocument()
      .catch(() => undefined);
    const host = document.querySelector(".host") as HTMLElement;
    expect(host.shadowRoot).not.toBeNull();
    expect(host.shadowRoot!.adoptedStyleSheets.length).toBeGreaterThan(0);
    expect(document.querySelectorAll("style").length).toBe(before);
  });
});
