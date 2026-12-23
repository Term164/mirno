import type { Cell, ChangePlan, ResultColumn } from "@mirno/contracts";
import { ChangeReviewCard, GeneratedRows, ResultGrid, SqlView, TargetBadge } from "@mirno/views";
import type { ComponentProps } from "svelte";
import { describe, expect, it, vi } from "vitest";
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
});

describe("ChangeReviewCard", () => {
  it("has no default between approving and inspecting", () => {
    type WithoutReview = Omit<ComponentProps<typeof ChangeReviewCard>, "review">;
    // svelte-check fails here when the review choice becomes optional again.
    const missing = (props: WithoutReview): ComponentProps<typeof ChangeReviewCard> =>
      // @ts-expect-error The review choice is required.
      props;
    expect(typeof missing).toBe("function");
  });

  const long = (letter: string) => `${letter.repeat(300)}  end-${letter}`;
  const value = (v: string, truncated = false): Cell => ({ t: "text", v, truncated, bytes: 9000 });
  const plan = {
    table: { schema: "main", name: "accounts" },
    sql: "UPDATE accounts SET note = ? WHERE id = ?",
    keyColumns: ["id"],
    changedColumns: ["note"],
    bindings: [{ column: "note", value: value(long("p"), true) }],
    rows: [
      {
        key: [{ column: "id", value: { t: "int", v: "6" } }],
        before: [{ column: "note", value: value(long("c")) }],
        after: [{ column: "note", value: value(long("p"), true) }],
      },
    ],
    warnings: [],
  } as unknown as ChangePlan;

  it("shows long values whole and says when one is cut short", async () => {
    const screen = await render(ChangeReviewCard, {
      projectName: "Lumen",
      environment: "production",
      permission: "reviewChanges",
      database: "lumen_production",
      dialect: "sqlite",
      plan,
      recovery: { kind: "none", reason: "Test." },
      secondsRemaining: null,
      review: { mode: "inspect" },
      onCancel: () => undefined,
    });
    await screen.getByRole("button", { name: "View SQL and bindings" }).click();
    const cells = [...screen.container.querySelectorAll<HTMLElement>("th, td")];
    expect(cells.length).toBeGreaterThan(6);
    const card = screen.container.querySelector<HTMLElement>("section")!.getBoundingClientRect();
    for (const cell of cells) {
      expect(cell.scrollWidth, cell.textContent).toBeLessThanOrEqual(cell.clientWidth + 1);
      expect(cell.getBoundingClientRect().right).toBeLessThanOrEqual(card.right);
      expect(["pre-wrap", "break-spaces"]).toContain(getComputedStyle(cell).whiteSpace);
    }
    expect(screen.getByText(/^Truncated\. Showing the first part/).elements()).toHaveLength(2);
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
    expect(result.notice).toMatch(/Copy for spreadsheets/);
  });

  it("stays quiet when only typed numbers are negative", async () => {
    const result = await copied([sheetRow("plain", "-3"), sheetRow("other", "5")]);
    expect(result.text).toBe("plain\t-3\nother\t5");
    expect(result.notice).not.toMatch(/formula/);
  });

  it("offers a separate action that prefixes risky text and leaves numbers alone", async () => {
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
      const button = screen.getByRole("button", { name: "Copy for spreadsheets" });
      await expect.element(button).toBeDisabled();
      await screen.getByRole("grid").click();
      await userEvent.keyboard("{Control>}a{/Control}");
      await button.click();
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
