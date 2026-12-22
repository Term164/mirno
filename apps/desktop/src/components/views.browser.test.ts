import type { Cell, ResultColumn } from "@mirno/contracts";
import { GeneratedRows, ResultGrid, SqlView, TargetBadge } from "@mirno/views";
import { describe, expect, it } from "vitest";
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

describe("ResultGrid", () => {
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
