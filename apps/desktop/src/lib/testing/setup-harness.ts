import type { ConnectionDraft, SetupRequest } from "@mirno/contracts";
import { afterEach } from "vitest";
import type { FocusSignal } from "../focus.svelte";
import { SetupClient } from "../setup/client";
import { SetupState } from "../setup/state.svelte";
import { createMemorySetupTransport, newDraft, type MemorySetupOptions } from "./setup-memory";

const opened: SetupState[] = [];
export const SECRET = "hunter2-but-longer";

export async function open(
  options: MemorySetupOptions = {},
  projectId: string | null = "prj_mine",
) {
  const transport = createMemorySetupTransport(options);
  const state = new SetupState(new SetupClient(transport), {
    projectId,
    connectionId: options.draft?.connectionId ?? null,
  });
  opened.push(state);
  await state.load();
  return { state, transport };
}

export function fill(state: SetupState): void {
  state.values.name = "Billing";
  state.values.host = "db.example.test";
  state.values.database = "billing";
  state.values.user = "reader";
  state.values.environment = "local";
}

export function sent<K extends SetupRequest["kind"]>(requests: SetupRequest[], kind: K) {
  return requests.filter((r): r is Extract<SetupRequest, { kind: K }> => r.kind === kind);
}

export function existing(over: Partial<ConnectionDraft> = {}): ConnectionDraft {
  const draft = newDraft("prj_mine");
  if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
  draft.endpoint.server.host = "db.example.test";
  draft.endpoint.server.database = "billing";
  draft.endpoint.server.user = "reader";
  return {
    ...draft,
    connectionId: "con_1",
    baseRevision: 3,
    name: "Billing",
    environment: "production",
    ...over,
  };
}

afterEach(() => {
  for (const state of opened.splice(0)) state.dispose();
});

afterEach(() => {
  for (const state of opened.splice(0)) state.dispose();
});

/** Whether focus was asked for since the last time anyone looked. Looking answers the request. */
export function focusAsked(signal: FocusSignal): boolean {
  let asked = false;
  signal.consume(() => (asked = true));
  return asked;
}
