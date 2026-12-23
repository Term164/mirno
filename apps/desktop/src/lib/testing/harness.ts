import { MirnoClient, type Request, type ServiceError } from "@mirno/contracts";
import { afterEach } from "vitest";
import { AppState } from "../state/app.svelte";
import { fixture, type FixtureName } from "./fixtures";
import { createMemoryTransport } from "./memory-transport";
import { until } from "./wait";

const opened: AppState[] = [];

afterEach(() => {
  for (const app of opened.splice(0)) app.dispose();
});

/** A window on the in-memory service, started and showing what the fixture opens. */
export async function open(
  name: FixtureName,
  options: Parameters<typeof createMemoryTransport>[1] = {},
) {
  const { seed, open: initial } = fixture(name);
  const transport = createMemoryTransport(seed, {
    streamDelayMs: 0,
    agentDelayMs: 0,
    confirmDelayMs: 20,
    ...options,
  });
  const app = new AppState(new MirnoClient(transport));
  opened.push(app);
  await app.start();
  if (initial.artifactId) await app.queries.focusArtifact(initial.artifactId, null);
  return { app, transport };
}

/** Lets a test hold back the answer to one kind of request. */
export function gate(transport: ReturnType<typeof createMemoryTransport>, kind: Request["kind"]) {
  const send = transport.send.bind(transport);
  const waiting: (() => void)[] = [];
  const seen: Request[] = [];
  let fail: ServiceError | null = null;
  let closed = false;
  transport.send = async (request) => {
    if (request.kind !== kind) return send(request);
    seen.push(request);
    if (fail) return { kind: "error", error: fail };
    const answer = await send(request);
    if (closed) await new Promise<void>((resolve) => waiting.push(resolve));
    return answer;
  };
  return {
    seen,
    close: () => (closed = true),
    release: async (index = 0) => {
      await until(() => waiting.length > index);
      waiting.splice(index, 1)[0]?.();
    },
    open: () => (closed = false),
    fail: (error: ServiceError | null) => (fail = error),
  };
}

/** Another project with a copy of the first one's local connection. */
export function secondProject(app: AppState, transport: ReturnType<typeof createMemoryTransport>) {
  const local = app.projectConnections.find((c) => c.environment === "local")!;
  const connection = { ...local, id: "con_other", projectId: "prj_other", name: "Other local" };
  const project = {
    ...app.project!,
    id: "prj_other",
    name: "Other",
    defaultConnectionId: connection.id,
  };
  transport.service.connections = [...transport.service.connections, connection];
  transport.service.projects = [...transport.service.projects, project];
  app.projects = [...app.projects, project];
  app.connections.list = [...app.connections.list, connection];
  return project;
}

export const lost: ServiceError = { code: "INTERNAL", message: "It was not saved." };
