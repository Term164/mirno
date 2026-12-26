import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cdp, page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import "../app.css";
import { fixture, type FixtureName } from "../lib/testing/fixtures";
import { createMemoryTransport, type MemorySeed } from "../lib/testing/memory-transport";

type Motion = "reduce" | "no-preference";

const prefers = (value: Motion | "") =>
  cdp().send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-motion", value }],
  });

/** What moves from now on: how long, and which properties. */
function watch() {
  const seen: { of: Element; ms: number; properties: string[] }[] = [];
  let watching = true;
  const known = new Set<Animation>();
  const look = () => {
    for (const animation of document.getAnimations()) {
      const { effect } = animation;
      if (known.has(animation) || !(effect instanceof KeyframeEffect) || !effect.target) continue;
      known.add(animation);
      const OF_THE_FRAME = new Set(["offset", "computedOffset", "easing", "composite"]);
      const properties = effect
        .getKeyframes()
        .flatMap((frame) => Object.keys(frame).filter((key) => !OF_THE_FRAME.has(key)));
      seen.push({
        of: effect.target,
        ms: Number(effect.getComputedTiming().duration),
        properties: [...new Set(properties)],
      });
    }
    if (watching) requestAnimationFrame(look);
  };
  look();
  return { seen, stop: () => (watching = false) };
}

async function mountWindow(name: FixtureName, change?: (seed: MemorySeed) => void) {
  const { seed, open } = fixture(name);
  change?.(seed);
  const transport = createMemoryTransport(seed);
  const client = new MirnoClient(transport);
  const screen = await render(App, { client, transport, startupError: null, initial: open });
  return { screen, service: transport.service };
}

beforeEach(() => page.viewport(1440, 900));
afterEach(() => prefers(""));

describe("motion", () => {
  it("fades a dialog in and moves nothing", async () => {
    await prefers("no-preference");
    const { screen } = await mountWindow("fresh");
    const settings = screen.getByRole("button", { name: "Settings" });
    await expect.element(settings).toBeVisible();
    const { seen, stop } = watch();
    await settings.click();
    await expect.element(page.getByRole("dialog")).toBeVisible();
    await expect
      .poll(() => seen.filter(({ of }) => of.matches(".mirno-modal, .mirno-overlay")))
      .toHaveLength(2);
    stop();
    for (const { ms, properties } of seen) {
      expect(ms).toBe(160);
      expect(properties).toEqual(["opacity"]);
    }
  });

  it("takes no time for somebody who asked for less of it", async () => {
    await prefers("reduce");
    const { screen } = await mountWindow("fresh");
    const { seen, stop } = watch();
    await screen.getByRole("button", { name: "Settings" }).click();
    await expect.element(page.getByRole("dialog")).toBeVisible();
    stop();
    expect(seen.filter(({ ms }) => ms > 0)).toEqual([]);
  });

  it("fades in the receipt of a change that is on the screen while it is saved", async () => {
    await prefers("no-preference");
    const { seed } = fixture("receipt");
    const saved = seed.proposals!.find((p) => p.state.kind === "committed")!;
    const receipt = seed.receipts!.find((r) => r.proposalId === saved.id)!;
    const { screen, service } = await mountWindow("receipt", (s) => {
      s.proposals = [{ ...saved, state: { kind: "executing" } }];
      s.receipts = [];
    });
    await expect.element(screen.getByText("Applying the change")).toBeVisible();
    const { seen, stop } = watch();
    service.receipts = [receipt];
    service.proposals = [saved];
    service.emit({ kind: "receipt", receipt });
    service.emit({ kind: "proposal", proposal: saved });
    await expect.element(screen.getByText("Applying the change")).not.toBeInTheDocument();
    await expect.poll(() => seen.length).toBeGreaterThan(0);
    stop();
    for (const { ms, properties } of seen) {
      expect(ms).toBe(160);
      expect(properties).toEqual(["opacity"]);
    }
  });

  it("does not fade in what was there when a tab opened", async () => {
    await prefers("no-preference");
    const { seen, stop } = watch();
    const { screen } = await mountWindow("receipt");
    await expect.element(screen.getByRole("button", { name: "Revert" })).toBeVisible();
    stop();
    expect(seen).toEqual([]);
  });
});
