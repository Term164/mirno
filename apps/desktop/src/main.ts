import { mount } from "svelte";
import { MirnoClient, type Transport } from "@mirno/contracts";
import App from "./App.svelte";
import "./app.css";
import { prefs } from "./lib/prefs.svelte";
import { createTransport } from "./lib/transport";

prefs.load();

const target = document.getElementById("app");
if (!target) throw new Error("The page has no #app element.");

/**
 * Fixtures are for development and tests only. The branch below is removed from production
 * builds, so the in-memory service and its sample data never ship.
 */
async function start(): Promise<void> {
  let transport: Transport | null = null;
  let startupError: Error | null = null;
  let fixtureName: string | null = null;

  if (import.meta.env.DEV) {
    const params = new URLSearchParams(location.search);
    fixtureName = params.get("fixture");
    if (fixtureName !== null) {
      const { mountFixture } = await import("./lib/testing/mount");
      await mountFixture(target as HTMLElement, fixtureName);
      return;
    }
  }

  try {
    transport = await createTransport();
  } catch (error) {
    startupError = error instanceof Error ? error : new Error("The app could not start.");
  }

  mount(App, {
    target: target as HTMLElement,
    props: { client: transport ? new MirnoClient(transport) : null, transport, startupError },
  });
}

void start();
