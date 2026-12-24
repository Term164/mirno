import { afterEach, describe, expect, it } from "vitest";
import {
  cutOff,
  faintEdges,
  hiddenFocus,
  lostRows,
  overflow,
  standardProblems,
} from "../lib/testing/accessibility";

const show = (html: string) => (document.body.innerHTML = `<main><h1>Page</h1>${html}</main>`);

afterEach(() => (document.body.innerHTML = ""));

/** The scenes pass because nothing is wrong, not because the checks see nothing. */
describe("the checks see", () => {
  it("a button without a name and text that hardly shows", async () => {
    show(`<button></button><p style="color: #bbb; background: #fff">Faint</p>`);
    const found = (await standardProblems()).join("\n");
    expect(found).toContain("button-name");
    expect(found).toContain("color-contrast");
  });

  it("an edge below 3:1, also when it is half transparent", () => {
    show(`<button style="border: 1px solid #d4dbd6; background: #fff">Rule</button>
      <button style="border: 1px solid rgb(0 0 0 / 20%); background: #fff">Half</button>
      <button style="border: 1px solid #6c7e7c; background: #fff">Edge</button>`);
    expect(faintEdges().map((line) => /"(.*)"/.exec(line)![1])).toEqual(["Rule", "Half"]);
  });

  it("a control that does not show the focus", async () => {
    show(`<button style="outline: none">Hidden</button>
      <button style="outline-color: red">Shown</button>`);
    const found = await hiddenFocus();
    expect(found).toHaveLength(1);
    expect(found[0]).toContain("Hidden");
  });

  it("a button outside the window, but not one that can be scrolled to", () => {
    show(`<button style="position: fixed; left: -500px">Lost</button>
      <div style="overflow: auto; height: 40px"><p style="height: 5000px"></p><button>Below</button></div>`);
    expect(cutOff()).toHaveLength(1);
    expect(cutOff()[0]).toContain("Lost");
  });

  it("a page wider than its window and a table without room for a row", () => {
    show(`<div style="width: 5000px">Wide</div>
      <div role="grid" style="height: 40px; overflow: hidden">
        <div role="row" style="height: 30px"></div><div role="row" style="height: 30px"></div>
      </div>`);
    expect(overflow()).toHaveLength(1);
    expect(lostRows()).toHaveLength(1);
  });
});
