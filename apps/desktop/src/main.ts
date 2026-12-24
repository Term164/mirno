import { mount } from "svelte";
import { MirnoClient } from "@mirno/contracts";
import App from "./App.svelte";
import "./app.css";
import { prefs } from "./lib/prefs.svelte";
import { surfaceAddress } from "./lib/surface-page";
import { createTransport } from "./lib/transport";

prefs.load();

const target = document.getElementById("app");
if (!target) throw new Error("The page has no #app element.");

/** A window that cannot get its transport still opens, to say why. */
async function connect<T>(
  open: () => Promise<T>,
  failed: string,
): Promise<{ transport: T | null; startupError: Error | null }> {
  try {
    return { transport: await open(), startupError: null };
  } catch (error) {
    return { transport: null, startupError: error instanceof Error ? error : new Error(failed) };
  }
}

/** The setup window is the same bundle with `?surface=setup`. Its address says what to open. */
async function startSetup(target: HTMLElement, params: URLSearchParams): Promise<void> {
  const { SetupClient } = await import("./lib/setup/client");
  const { transport, startupError } = await connect(async () => {
    const { createSetupTransport } = await import("./lib/transport/setup");
    return new SetupClient(await createSetupTransport());
  }, "The setup window could not start.");
  const { default: SetupApp } = await import("./components/setup/SetupApp.svelte");
  mount(SetupApp, {
    target,
    props: {
      client: transport,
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
  const { transport, startupError } = await connect(async () => {
    const { createReviewTransport } = await import("./lib/transport/review");
    return createReviewTransport();
  }, "The review window could not start.");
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
  const params = new URLSearchParams(location.search);

  if (import.meta.env.DEV) {
    const fixtureName = params.get("fixture");
    if (fixtureName !== null) {
      const { mountFixture } = await import("./lib/testing/mount");
      await mountFixture(target as HTMLElement, fixtureName);
      return;
    }
  }

  switch (params.get("surface")) {
    case "setup":
      await startSetup(target as HTMLElement, params);
      return;
    case "review":
      await startReview(target as HTMLElement, params);
      return;
  }

  const { transport, startupError } = await connect(createTransport, "The app could not start.");

  mount(App, {
    target: target as HTMLElement,
    props: { client: transport ? new MirnoClient(transport) : null, transport, startupError },
  });
}

void start();
