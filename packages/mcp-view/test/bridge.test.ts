import { describe, expect, it, vi } from "vitest";
import { HostBridge, PROTOCOL_VERSION, type HostContext } from "../src/bridge";

/** Two windows that talk to each other the way an iframe and its host do. */
function pair() {
  type Listener = (event: { source: unknown; data: unknown }) => void;
  const listeners: Listener[] = [];
  const toHost: unknown[] = [];
  const view = {
    addEventListener: (_type: string, listener: Listener) => listeners.push(listener),
    removeEventListener: (_type: string, listener: Listener) => {
      const at = listeners.indexOf(listener);
      if (at >= 0) listeners.splice(at, 1);
    },
  };
  const host = { postMessage: (message: unknown) => toHost.push(message) };
  const deliver = (data: unknown, source: unknown = host) => {
    for (const listener of [...listeners]) listener({ source, data });
  };
  return {
    view: view as unknown as Window,
    host: host as unknown as Window,
    toHost,
    deliver,
    listeners,
  };
}

function setup(overrides: Partial<ConstructorParameters<typeof HostBridge>[0]["handlers"]> = {}) {
  const w = pair();
  const contexts: HostContext[] = [];
  const results: unknown[] = [];
  const bridge = new HostBridge({
    host: w.host,
    self: w.view,
    appInfo: { name: "test", version: "0" },
    initializeTimeoutMs: 50,
    handlers: {
      onHostContext: (c) => contexts.push(c),
      onToolResult: (r) => results.push(r),
      ...overrides,
    },
  });
  return { ...w, bridge, contexts, results };
}

const initResult = {
  protocolVersion: PROTOCOL_VERSION,
  hostInfo: { name: "h" },
  hostContext: { theme: "dark" },
};

describe("HostBridge", () => {
  it("sends ui/initialize, then initialized, and reports the host context", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    const request = t.toHost[0] as { id: number; method: string; params: Record<string, unknown> };
    expect(request.method).toBe("ui/initialize");
    expect(request.params["protocolVersion"]).toBe(PROTOCOL_VERSION);
    expect(request.params["appInfo"]).toEqual({ name: "test", version: "0" });
    expect(request.params["appCapabilities"]).toEqual({ availableDisplayModes: ["inline"] });
    t.deliver({ jsonrpc: "2.0", id: request.id, result: initResult });
    await connecting;
    expect(t.toHost[1]).toEqual({
      jsonrpc: "2.0",
      method: "ui/notifications/initialized",
      params: {},
    });
    expect(t.contexts).toEqual([{ theme: "dark" }]);
  });

  it("delivers tool results and merges partial context updates", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    t.deliver({ jsonrpc: "2.0", id: 1, result: initResult });
    await connecting;
    t.deliver({ jsonrpc: "2.0", method: "ui/notifications/tool-result", params: { content: [] } });
    expect(t.results).toEqual([{ content: [] }]);
    t.deliver({
      jsonrpc: "2.0",
      method: "ui/notifications/host-context-changed",
      params: { locale: "sl-SI" },
    });
    expect(t.contexts.at(-1)).toEqual({ theme: "dark", locale: "sl-SI" });
  });

  it("ignores messages from any other window", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    t.deliver({ jsonrpc: "2.0", id: 1, result: initResult }, { other: true });
    t.deliver(
      { jsonrpc: "2.0", method: "ui/notifications/tool-result", params: { evil: true } },
      { other: true },
    );
    t.deliver({ jsonrpc: "2.0", id: 1, result: initResult });
    await connecting;
    expect(t.results).toEqual([]);
  });

  it("ignores things that are not JSON-RPC", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    t.deliver("owned");
    t.deliver({ method: "ui/notifications/tool-result", params: {} });
    t.deliver({ jsonrpc: "2.0", id: 1, result: initResult });
    await connecting;
    expect(t.results).toEqual([]);
  });

  it("answers ping and runs teardown before answering it", async () => {
    const order: string[] = [];
    const t = setup({
      onTeardown: async () => {
        await Promise.resolve();
        order.push("teardown");
      },
    });
    const connecting = t.bridge.connect();
    t.deliver({ jsonrpc: "2.0", id: 1, result: initResult });
    await connecting;
    t.deliver({ jsonrpc: "2.0", id: 7, method: "ping" });
    expect(t.toHost.at(-1)).toEqual({ jsonrpc: "2.0", id: 7, result: {} });
    t.deliver({ jsonrpc: "2.0", id: 8, method: "ui/resource-teardown", params: { reason: "x" } });
    await vi.waitFor(() => expect(t.toHost.at(-1)).toEqual({ jsonrpc: "2.0", id: 8, result: {} }));
    expect(order).toEqual(["teardown"]);
  });

  it("calls its tools through the host, and waits as long as the host needs", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    const hostCapabilities = { serverTools: {} };
    t.deliver({ jsonrpc: "2.0", id: 1, result: { ...initResult, hostCapabilities } });
    await connecting;
    expect(t.bridge.canCallTools).toBe(true);
    const answer = t.bridge.callTool("read_view", { ticket: "vtk_1", page: 0 });
    expect(t.toHost.at(-1)).toEqual({
      jsonrpc: "2.0",
      id: 2,
      method: "tools/call",
      params: { name: "read_view", arguments: { ticket: "vtk_1", page: 0 } },
    });
    await new Promise((resolve) => setTimeout(resolve, 80));
    t.deliver({ jsonrpc: "2.0", id: 2, result: { content: [] } });
    expect(await answer).toEqual({ content: [] });

    const refused = t.bridge.callTool("open_workspace", { artifactId: "art_1" });
    t.deliver({ jsonrpc: "2.0", id: 3, error: { code: -32000, message: "session-stopped" } });
    await expect(refused).rejects.toThrow("session-stopped");
  });

  it("knows a host that does not pass tool calls on", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    t.deliver({ jsonrpc: "2.0", id: 1, result: initResult });
    await connecting;
    expect(t.bridge.canCallTools).toBe(false);
  });

  it("refuses requests it does not serve", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    t.deliver({ jsonrpc: "2.0", id: 1, result: initResult });
    await connecting;
    t.deliver({ jsonrpc: "2.0", id: 5, method: "tools/call", params: { name: "anything" } });
    expect(t.toHost.at(-1)).toMatchObject({ id: 5, error: { code: -32601 } });
  });

  it("gives up when the host never answers, and stops listening", async () => {
    const t = setup();
    await expect(t.bridge.connect()).rejects.toThrow("did not answer");
    expect(t.listeners).toHaveLength(0);
  });

  it("reports an error from the host", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    t.deliver({ jsonrpc: "2.0", id: 1, error: { code: -32000, message: "No." } });
    await expect(connecting).rejects.toThrow("No.");
  });

  it("sends only the size notification after connecting", async () => {
    const t = setup();
    const connecting = t.bridge.connect();
    t.deliver({ jsonrpc: "2.0", id: 1, result: initResult });
    await connecting;
    t.bridge.sendSizeChanged(320, 400);
    expect(t.toHost.at(-1)).toEqual({
      jsonrpc: "2.0",
      method: "ui/notifications/size-changed",
      params: { width: 320, height: 400 },
    });
  });
});
