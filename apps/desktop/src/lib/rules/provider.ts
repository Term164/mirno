import { defaults, unknownKind, type Provider, type ProviderModel } from "@mirno/contracts";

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

const EFFORT_NAMES = new Map(Object.entries(defaults.agents.effortNames));

/** How hard a model thinks, in a word. A program can have levels that Mirno has no word for. */
export function effortName(effort: string): string {
  return EFFORT_NAMES.get(effort) ?? effort.charAt(0).toUpperCase() + effort.slice(1);
}

/** Who answers the next question, as short as it can be said. */
export function answererLabel(
  provider: Provider | null,
  model: ProviderModel | null,
  effort: string | null,
): string {
  if (!provider) return "No provider";
  if (!model || provider.status.kind !== "ready") return provider.name;
  return effort === null ? model.name : `${model.name} · ${effortName(effort)}`;
}

/** The few models to show first: those used last, then the first ones of the program, in its order. */
export function shortList(
  models: readonly ProviderModel[],
  used: readonly string[],
  max: number,
): ProviderModel[] {
  const own = models.map(({ id }) => id);
  const known = used.filter((id) => own.includes(id));
  const shown = new Set([...new Set([...known, ...own])].slice(0, max));
  return models.filter(({ id }) => shown.has(id));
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

export interface SetupStep {
  text: string;
  /** For a terminal. Null when no command helps. */
  command: string | null;
  /** Which account it takes, said before anything is installed or signed in to. */
  account: string | null;
}

/** The one thing a person has to do next to use a provider. Null when nothing is in the way. */
export function nextStep({ status, setup }: Provider): SetupStep | null {
  if (setup && status.kind === "notInstalled")
    return {
      text: "Paste this into a terminal to install it:",
      command: setup.install,
      account: setup.account,
    };
  if (setup?.signIn && status.kind === "notAuthenticated")
    return {
      text: "It is installed. Paste this into a terminal to sign in:",
      command: setup.signIn,
      account: setup.account,
    };
  const text = providerObstacle(status);
  return text === null ? null : { text, command: null, account: null };
}
