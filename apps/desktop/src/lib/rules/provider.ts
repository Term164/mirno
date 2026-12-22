import { unknownKind, type Provider } from "@mirno/contracts";

/** What the agent pane says about a provider's state. */
export function providerStatusText(status: Provider["status"] | undefined): string {
  if (!status) return "No provider";
  switch (status.kind) {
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
