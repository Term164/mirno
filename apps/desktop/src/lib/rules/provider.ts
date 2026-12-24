import { unknownKind, type Provider } from "@mirno/contracts";

/** Whether a question can be asked, as far as is known. One that is still being checked may be ready. */
export function canBeAsked(provider: Provider | null): boolean {
  return provider?.status.kind === "ready" || provider?.status.kind === "checking";
}

/** What the agent pane says about a provider's state. */
export function providerStatusText(status: Provider["status"] | undefined): string {
  if (!status) return "No provider";
  switch (status.kind) {
    case "checking":
      return "Checking";
    case "ready":
      return "Ready";
    case "notInstalled":
      return "Not installed";
    case "notAuthenticated":
      return "Not signed in";
    case "unsupportedVersion":
      return "Unsupported version";
    case "unavailable":
      return "Unavailable";
    default:
      return unknownKind(status, "Unavailable", "provider status");
  }
}

/** What is in the way of using a provider and what a person can do. Null when nothing is. */
export function providerObstacle(status: Provider["status"]): string | null {
  switch (status.kind) {
    case "checking":
    case "ready":
      return null;
    case "notInstalled":
      return "Install its command line tool, then check again.";
    case "notAuthenticated":
      return "Sign in with its own app or command, then check again.";
    case "unsupportedVersion":
    case "unavailable":
      return status.reason;
    default:
      return unknownKind(status, null, "provider status");
  }
}
