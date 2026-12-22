import "./app.css";
import { afterEach, describe, expect, it } from "vitest";

function add(html: string): HTMLElement {
  document.body.innerHTML = html;
  return document.body.firstElementChild as HTMLElement;
}

afterEach(() => (document.body.innerHTML = ""));

describe("the shared controls", () => {
  it("give a primary button the accent fill and a button without a class none", () => {
    const primary = getComputedStyle(add(`<button class="m-btn primary">Run</button>`));
    expect(primary.backgroundColor).toBe(primary.borderTopColor);
    expect(primary.minHeight).toBe("28px");
    expect(getComputedStyle(add("<button>Plain</button>")).borderTopWidth).toBe("0px");
  });

  it("show that a button is disabled by more than its colour", () => {
    expect(
      getComputedStyle(add(`<button class="m-btn primary" disabled>Run</button>`)),
    ).toMatchObject({ borderTopStyle: "dashed", cursor: "not-allowed" });
  });

  it("give every kind of disabled button the same muted look", () => {
    const look = (kind: string) => {
      const { color, borderTopColor, borderTopStyle } = getComputedStyle(
        add(`<button class="m-btn ${kind}" disabled>A</button>`),
      );
      return { color, borderTopColor, borderTopStyle };
    };
    const plain = look("");
    for (const kind of ["primary", "accent", "danger", "danger solid"])
      expect(look(kind), kind).toEqual(plain);
    const fill = (html: string) => getComputedStyle(add(html)).backgroundColor;
    expect(fill(`<button class="m-btn danger solid" disabled>A</button>`)).toBe(
      fill(`<button class="m-btn primary" disabled>A</button>`),
    );
  });

  it("let a component's own rule win without more specificity", () => {
    const button = add(
      `<div><style>.own{padding-left:40px}</style><button class="m-btn own">A</button></div>`,
    ).querySelector("button")!;
    expect(getComputedStyle(button).paddingLeft).toBe("40px");
  });
});

describe("tokens", () => {
  it("define the card corner that cards use", () => {
    const value = getComputedStyle(document.documentElement).getPropertyValue(
      "--mirno-radius-card",
    );
    expect(value.trim()).not.toBe("");
  });
});
