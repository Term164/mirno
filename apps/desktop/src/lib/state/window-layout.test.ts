import { defaults } from "@mirno/contracts";
import { afterEach, describe, expect, it } from "vitest";
import { defaultLayout } from "../layout";
import { prefs } from "../prefs.svelte";
import { open } from "../testing/harness";
import { WindowLayout } from "./window-layout.svelte";

const { collapseAgentBelowPx, collapseRailBelowPx } = defaults.layout;
const WIDE = collapseAgentBelowPx + 400;
const NARROW = collapseRailBelowPx - 100;

afterEach(() => prefs.setLayout(defaultLayout()));

/** A window of this width with a query tab in front, after its conversation was in use or not. */
async function beside(width: number, typed = "") {
  const { app } = await open("fresh");
  const layout = new WindowLayout(app);
  layout.width = width;
  layout.settle();
  app.threads.composer.text = typed;
  expect(layout.home).toBe(true);
  await app.queries.newQueryTab({ sql: "SELECT 1" });
  layout.settle();
  expect(layout.home).toBe(false);
  return { app, layout };
}

describe("the panes of the window", () => {
  it("keep the conversation beside a tab only when it was in use", async () => {
    expect((await beside(WIDE)).layout.panes.agentDocked).toBe(false);
    expect((await beside(WIDE, "How many")).layout.panes.agentDocked).toBe(true);
  });

  it("bring back a pane that was closed beside an earlier tab once it is used again", async () => {
    prefs.setLayout({ ...defaultLayout(), agentOpen: false });
    expect((await beside(WIDE, "How many")).layout.panes.agentDocked).toBe(true);
  });

  it("lie over the work where they do not fit, one at a time", async () => {
    const { layout } = await beside(NARROW);
    layout.show("rail");
    expect(layout.overlay).toBe("rail");
    layout.show("agent");
    expect(layout.overlay).toBe("agent");
    expect(layout.conversationShown).toBe(true);
    layout.show("agent");
    expect(layout.overlay).toBe("agent");
    expect(layout.closeOverlay()).toBe(true);
    expect(layout.closeOverlay()).toBe(false);
    expect(layout.conversationShown).toBe(false);
  });

  it("are closed by a second press, and stay closed", async () => {
    const { layout } = await beside(WIDE);
    layout.toggle("rail");
    expect(layout.panes.railDocked).toBe(false);
    expect(prefs.layout.railOpen).toBe(false);
    layout.toggle("rail");
    expect(layout.panes.railDocked).toBe(true);
  });

  it("make room when the conversation takes the window again", async () => {
    const { app, layout } = await beside(NARROW);
    layout.show("agent");
    app.tabs.hide();
    layout.settle();
    expect(layout.home).toBe(true);
    expect(layout.overlay).toBeNull();
    expect(layout.conversationShown).toBe(true);
  });
});

describe("what the service asks of the window", () => {
  it("waits for a window that is not there yet, and is done once", async () => {
    const { app } = await open("fresh");
    const done: string[] = [];
    const window = { showWork: () => undefined, menu: (action: string) => void done.push(action) };
    app.handle({ kind: "menu", action: "reportProblem" });
    const leave = app.attachWindow(window);
    app.handle({ kind: "menu", action: "showShortcuts" });
    leave();
    app.attachWindow(window);
    expect(done).toEqual(["reportProblem", "showShortcuts"]);
  });
});
