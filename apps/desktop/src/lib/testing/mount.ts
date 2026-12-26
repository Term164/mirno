import { MirnoClient, defaults } from "@mirno/contracts";
import { mount } from "svelte";
import App from "../../App.svelte";
import ReviewApp from "../../components/review/ReviewApp.svelte";
import Components from "./Components.svelte";
import Gallery from "./Gallery.svelte";
import { prefs } from "../prefs.svelte";
import { FIXTURE_NAMES, fixture, type FixtureName } from "./fixtures";
import { sleep } from "./memory/failure";
import { createMemoryTransport } from "./memory-transport";
import { createMemoryReview } from "./review-memory";

const isFixtureName = (name: string): name is FixtureName =>
  (FIXTURE_NAMES as readonly string[]).includes(name);

/**
 * Mounts a development fixture. `gallery` lists them, `components` shows the shared views on their
 * own, `review` the review window, and any fixture name opens the whole window on an in-memory service.
 */
export async function mountFixture(target: HTMLElement, name: string): Promise<void> {
  if (name === "gallery") {
    mount(Gallery, { target });
    return;
  }
  if (name === "components") {
    mount(Components, { target });
    return;
  }
  if (name === "review") {
    const dialogMs = defaults.memoryService.gallery.confirmDelayMs;
    mount(ReviewApp, {
      target,
      props: {
        transport: createMemoryReview({ dialog: () => sleep(dialogMs) }),
        startupError: null,
        proposalId: "prp_accounts",
        // The sample holds one change, so there is no other one to go to.
        show: () => undefined,
      },
    });
    return;
  }
  if (!isFixtureName(name)) {
    mount(Gallery, { target, props: { unknown: name } });
    return;
  }
  const params = new URLSearchParams(location.search);
  const { seed, open } = fixture(name);
  prefs.setWelcomed(name !== "first-start");
  const transport = createMemoryTransport(seed, {
    streamDelayMs: Number(params.get("stream") ?? defaults.memoryService.gallery.streamDelayMs),
    confirmDelayMs: Number(params.get("confirm") ?? defaults.memoryService.gallery.confirmDelayMs),
    confirmChoice: params.get("confirmChoice") === "cancel" ? "cancel" : "allow",
    agentDelayMs: Number(params.get("agent") ?? defaults.memoryService.gallery.agentDelayMs),
  });
  mount(App, {
    target,
    props: { client: new MirnoClient(transport), transport, startupError: null, initial: open },
  });
}
