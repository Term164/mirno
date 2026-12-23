import type { AgentProgram, Provider } from "@mirno/contracts";
import type { MemoryService } from "../../memory-transport";
import { Failure, sleep } from "../failure";
import type { Handlers } from "./types";

/** What the person picks in the simulated file dialog. */
const PICKED = "/Users/sample/.local/bin/agent";

function withProgram(service: MemoryService, id: string): Provider {
  const provider = service.providers.find((p) => p.id === id);
  if (!provider) throw new Failure({ code: "NOT_FOUND", message: "That provider does not exist." });
  if (!provider.program)
    throw new Failure({
      code: "CAPABILITY_DISABLED",
      message: `${provider.name} has no program to choose here.`,
    });
  return provider;
}

function use(service: MemoryService, provider: Provider, program: AgentProgram): Provider {
  const next = { ...provider, program };
  service.providers = service.providers.map((p) => (p.id === provider.id ? next : p));
  service.emit({ kind: "providers", providers: service.providers });
  return next;
}

export const agentProgramHandlers = {
  chooseProgram: async (service, request) => {
    const provider = withProgram(service, request.providerId);
    if (service.options.confirmDelayMs > 0) await sleep(service.options.confirmDelayMs);
    if (service.options.confirmChoice === "cancel")
      return { kind: "chooseProgram", provider: null };
    const program = { path: PICKED, chosen: true };
    return { kind: "chooseProgram", provider: use(service, provider, program) };
  },
  forgetProgram: (service, request) => {
    const provider = withProgram(service, request.providerId);
    const program = { path: service.foundPrograms.get(provider.id) ?? null, chosen: false };
    return { kind: "forgetProgram", provider: use(service, provider, program) };
  },
} satisfies Partial<Handlers>;
