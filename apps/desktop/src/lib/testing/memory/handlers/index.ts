import type { Request, RequestKind, Response } from "@mirno/contracts";
import type { MemoryService } from "../../memory-transport";
import { Failure } from "../failure";
import { agentProgramHandlers } from "./agent-programs";
import { artifactHandlers } from "./artifacts";
import { changeHandlers } from "./changes";
import { clientHandlers } from "./clients";
import { reviewHandlers } from "./review";
import { threadHandlers } from "./threads";
import type { Handlers } from "./types";
import { workspaceHandlers } from "./workspace";

const handlers: Handlers = {
  ...workspaceHandlers,
  ...threadHandlers,
  ...artifactHandlers,
  ...reviewHandlers,
  ...changeHandlers,
  ...clientHandlers,
  ...agentProgramHandlers,
};

/** Answers one request. A kind this service does not know is refused, never thrown at the page. */
export async function answer(service: MemoryService, request: Request): Promise<Response> {
  service.log.push(request);
  if (!Object.hasOwn(handlers, request.kind)) {
    throw new Failure({
      code: "INVALID_REQUEST",
      message: "The in-memory service does not know this request.",
    });
  }
  const handler: Handlers[RequestKind] = handlers[request.kind];
  return (handler as (service: MemoryService, request: Request) => Response | Promise<Response>)(
    service,
    request,
  );
}
