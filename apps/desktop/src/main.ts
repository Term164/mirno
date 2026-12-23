import { mount } from "svelte";
import { MirnoClient, type ReviewTransport, type Transport } from "@mirno/contracts";
import App from "./App.svelte";
import "./app.css";
import { prefs } from "./lib/prefs.svelte";
import { surfaceAddress } from "./lib/surface-page";
import { createTransport } from "./lib/transport";

prefs.load();

const target = document.getElementById("app");
if (!target) throw new Error("The page has no #app element.");

/** The setup window is the same bundle with `?surface=setup`. Its address says what to open. */
async function startSetup(target: HTMLElement, params: URLSearchParams): Promise<void> {
  const { SetupClient } = await import("./lib/setup/client");
  let client: InstanceType<typeof SetupClient> | null = null;
  let startupError: Error | null = null;
  try {
    const { createSetupTransport } = await import("./lib/transport/setup");
    client = new SetupClient(await createSetupTransport());
  } catch (error) {
    startupError = error instanceof Error ? error : new Error("The setup window could not start.");
  }
  const { default: SetupApp } = await import("./components/setup/SetupApp.svelte");
  mount(SetupApp, {
    target,
    props: {
      client,
      startupError,
      target: {
        projectId: params.get("projectId") || null,
        connectionId: params.get("connectionId") || null,
      },
    },
  });
}

/** The review window is the same bundle with `?surface=review`. Its address names the proposal. */
async function startReview(target: HTMLElement, params: URLSearchParams): Promise<void> {
  let transport: ReviewTransport | null = null;
  let startupError: Error | null = null;
  try {
    const { createReviewTransport } = await import("./lib/transport/review");
    transport = await createReviewTransport();
  } catch (error) {
    startupError = error instanceof Error ? error : new Error("The review window could not start.");
  }
  const { default: ReviewApp } = await import("./components/review/ReviewApp.svelte");
  mount(ReviewApp, {
    target,
    props: {
      transport,
      startupError,
      proposalId: params.get("proposalId") || null,
      show: (proposalId: string) =>
        location.assign(surfaceAddress("review", { proposalId }, location.href)),
    },
  });
}

/**
 * Fixtures are for development and tests only. The branch below is removed from production
 * builds, so the in-memory service and its sample data never ship.
 */
async function start(): Promise<void> {
  let transport: Transport | null = null;
  let startupError: Error | null = null;
  let fixtureName: string | null = null;

  if (import.meta.env.DEV) {
    const fixtureParams = new URLSearchParams(location.search);
    fixtureName = fixtureParams.get("fixture");
    if (fixtureName !== null) {
      const { mountFixture } = await import("./lib/testing/mount");
      await mountFixture(target as HTMLElement, fixtureName);
      return;
    }
  }

  const params = new URLSearchParams(location.search);
  switch (params.get("surface")) {
    case "setup":
      await startSetup(target as HTMLElement, params);
      return;
    case "review":
      await startReview(target as HTMLElement, params);
      return;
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
