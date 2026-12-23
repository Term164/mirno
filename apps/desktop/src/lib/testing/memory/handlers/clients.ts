import { defaults, type PairedClient } from "@mirno/contracts";
import { Failure, sleep } from "../failure";
import type { Handlers } from "./types";

const PROGRAM = "/Applications/Mirno.app/Contents/MacOS/mirno-mcp";
const KEY_FOLDER = "/Users/sample/Library/Application Support/Mirno/link/clients";

export const clientHandlers = {
  listClients: (service) => ({
    kind: "listClients",
    clients: service.clients,
    unavailable: null,
  }),
  pairClient: async (service, request) => {
    const name = request.name.trim();
    if (name === "")
      throw new Failure({ code: "INVALID_REQUEST", message: "Fill in the program name." });
    if ([...name].length > defaults.pairing.nameMaxChars)
      throw new Failure({
        code: "INVALID_REQUEST",
        message: `The program name is longer than ${defaults.pairing.nameMaxChars} characters.`,
      });
    if (service.clients.some((c) => c.name.toLowerCase() === name.toLowerCase()))
      throw new Failure({
        code: "NAME_TAKEN",
        message: `A program called ${name} is already paired. Choose another name.`,
      });
    if (!service.projects.some((p) => p.id === request.projectId))
      throw new Failure({ code: "NOT_FOUND", message: "That project does not exist." });
    if (service.options.confirmDelayMs > 0) await sleep(service.options.confirmDelayMs);
    if (service.options.confirmChoice === "cancel")
      throw new Failure({
        code: "PERMISSION_DENIED",
        message: "Pairing was not confirmed. Nothing was paired.",
      });
    const id = service.id("cli");
    const client: PairedClient = {
      id,
      projectId: request.projectId,
      name,
      createdAt: new Date().toISOString(),
      sessions: 0,
      start: { program: PROGRAM, arguments: ["--pairing", `${KEY_FOLDER}/${id}.json`] },
    };
    service.clients = [...service.clients, client];
    service.emit({ kind: "client", client });
    return { kind: "pairClient", client };
  },
  removeClient: (service, request) => {
    if (!service.clients.some((c) => c.id === request.clientId))
      throw new Failure({ code: "NOT_FOUND", message: "That program does not exist." });
    service.clients = service.clients.filter((c) => c.id !== request.clientId);
    service.access.clientRemoved(request.clientId);
    service.emit({ kind: "clientRemoved", clientId: request.clientId });
    return { kind: "removeClient" };
  },
} satisfies Partial<Handlers>;
