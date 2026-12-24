import { defaults } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import {
  clampSaved,
  computeLayout,
  defaultLayout,
  maxPaneWidth,
  resizePane,
  withConversation,
} from "./layout";

const saved = defaultLayout();

describe("computeLayout", () => {
  it("docks both panes at 1440 with the configured widths", () => {
    const layout = computeLayout(1440, saved);
    expect(layout).toMatchObject({
      railDocked: true,
      agentDocked: true,
      railPx: 240,
      agentPx: 440,
    });
    expect(layout.centerPx).toBe(1440 - 240 - 440);
  });

  it("keeps the agent pane closed until there is a conversation, unless the person decided", () => {
    const docked = (layout: typeof saved, hasConversation: boolean) =>
      computeLayout(1440, withConversation(layout, hasConversation)).agentDocked;
    expect(docked(saved, false)).toBe(false);
    expect(docked(saved, true)).toBe(true);
    expect(docked({ ...saved, agentOpen: true }, false)).toBe(true);
    expect(docked({ ...saved, agentOpen: false }, true)).toBe(false);
  });

  it("collapses the agent first on narrow windows", () => {
    const layout = computeLayout(1000, saved);
    expect(layout.railDocked).toBe(true);
    expect(layout.agentDocked).toBe(false);
    expect(layout.centerPx).toBe(1000 - 240);
  });

  it("collapses both panes at 700", () => {
    const layout = computeLayout(700, saved);
    expect(layout.railDocked).toBe(false);
    expect(layout.agentDocked).toBe(false);
    expect(layout.centerPx).toBe(700);
  });

  it("keeps a pane closed that the person closed, at any width", () => {
    expect(computeLayout(2000, { ...saved, agentOpen: false }).agentDocked).toBe(false);
  });

  it("does not dock a pane opened by hand when the centre would be too narrow", () => {
    expect(computeLayout(960, { ...saved, agentOpen: true }).agentDocked).toBe(false);
  });

  it("never lets the centre fall under its minimum while panes are docked", () => {
    for (let width = 1160; width <= 2400; width += 40) {
      const layout = computeLayout(width, saved);
      expect(layout.centerPx).toBeGreaterThanOrEqual(560);
    }
  });
});

describe("resizing", () => {
  it("clamps saved sizes", () => {
    expect(clampSaved({ ...saved, railPx: 10, agentPx: 5000, editorSplit: 4 })).toMatchObject({
      railPx: 200,
      agentPx: 720,
      editorSplit: 0.8,
    });
  });

  it("stops growing a pane when the centre would shrink under its minimum", () => {
    const layout = computeLayout(1300, saved);
    const grown = resizePane(saved, "agent", 600, 1300, layout);
    expect(grown.agentPx).toBe(maxPaneWidth("agent", 1300, layout));
    expect(1300 - layout.railPx - grown.agentPx).toBeGreaterThanOrEqual(560);
  });

  it("does not go below the minimum", () => {
    expect(resizePane(saved, "rail", 20, 1440, computeLayout(1440, saved)).railPx).toBe(200);
  });
});

describe("layout ranges", () => {
  it("come from the shared defaults", async () => {
    const { defaults } = await import("@mirno/contracts");
    const { RAIL_RANGE, AGENT_RANGE, SPLIT_RANGE } = await import("./layout");
    expect(RAIL_RANGE).toEqual({ min: defaults.layout.railMinPx, max: defaults.layout.railMaxPx });
    expect(AGENT_RANGE).toEqual({
      min: defaults.layout.agentMinPx,
      max: defaults.layout.agentMaxPx,
    });
    expect(SPLIT_RANGE.max).toBe(defaults.layout.editorSplitMax);
  });
});

describe("an injected config", () => {
  const narrow = {
    ...defaults.layout,
    railMinPx: 100,
    railMaxPx: 150,
    agentMinPx: 120,
    agentMaxPx: 200,
  };

  it("sets the pane ranges as well as the widths", () => {
    const clamped = clampSaved({ ...saved, railPx: 900, agentPx: 10 }, narrow);
    expect(clamped).toMatchObject({ railPx: 150, agentPx: 120 });
  });

  it("limits a resize to the range of that config", () => {
    const current = computeLayout(1440, saved, narrow);
    expect(resizePane(saved, "rail", 400, 1440, current, narrow).railPx).toBe(150);
    expect(resizePane(saved, "rail", 10, 1440, current, narrow).railPx).toBe(100);
  });
});
