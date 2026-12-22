import { describe, expect, it } from "vitest";
import type { ResponseEnvelope } from "@mirno/contracts";
import { BridgeTransport } from "./bridge";

class FakeSocket {
  static instances: FakeSocket[] = [];
  sent: unknown[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((message: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;

  constructor(readonly url: string) {
    FakeSocket.instances.push(this);
  }
  send(data: string): void {
    this.sent.push(JSON.parse(data));
  }
  close(): void {
    this.onclose?.();
  }
  receive(message: unknown): void {
    this.onmessage?.({ data: JSON.stringify(message) });
  }
}

function transport() {
  FakeSocket.instances = [];
  return new BridgeTransport({
    url: "ws://127.0.0.1:1/ws",
    token: "t".repeat(40),
    socket: FakeSocket as unknown as new (url: string) => WebSocket,
    reconnectDelaysMs: [1],
  });
}

async function connected() {
  const bridge = transport();
  const ready = bridge.connect();
  const socket = FakeSocket.instances[0]!;
  socket.onopen?.();
  socket.receive({ type: "ready" });
  await ready;
  return { bridge, socket };
}

describe("BridgeTransport", () => {
  it("sends the token in the first message, not the url", async () => {
    const { socket } = await connected();
    expect(socket.sent[0]).toEqual({ type: "hello", token: "t".repeat(40) });
    expect(socket.url).not.toContain("t".repeat(40));
  });

  it("answers requests with the matching response", async () => {
    const { bridge, socket } = await connected();
    const outcome = bridge.send({ kind: "bootstrap" });
    const sent = socket.sent[1] as { envelope: { requestId: string } };
    const reply: ResponseEnvelope = {
      protocol: 1,
      requestId: sent.envelope.requestId,
      outcome: { kind: "error", error: { code: "NOT_FOUND", message: "none" } },
    };
    socket.receive({ type: "response", envelope: reply });
    expect(await outcome).toEqual(reply.outcome);
  });

  it("reports a drop, fails waiting requests and never replays them", async () => {
    const { bridge, socket } = await connected();
    const states: string[] = [];
    bridge.onState((state) => states.push(state));
    const waiting = bridge.send({ kind: "bootstrap" });
    socket.close();
    const outcome = await waiting;
    expect(outcome.kind === "error" && outcome.error.code).toBe("DISCONNECTED");
    expect(states).toContain("disconnected");

    await new Promise((resolve) => setTimeout(resolve, 20));
    const next = FakeSocket.instances[1]!;
    expect(next).toBeDefined();
    next.onopen?.();
    next.receive({ type: "ready" });
    expect(next.sent.filter((m) => (m as { type: string }).type === "request")).toEqual([]);
    expect(bridge.state).toBe("connected");
    bridge.close();
  });

  it("refuses to send while disconnected", async () => {
    const { bridge, socket } = await connected();
    socket.close();
    const outcome = await bridge.send({ kind: "bootstrap" });
    expect(outcome.kind === "error" && outcome.error.code).toBe("DISCONNECTED");
    bridge.close();
  });

  it("fails the first connection with a readable error when the bridge refuses", async () => {
    const bridge = transport();
    const ready = bridge.connect();
    FakeSocket.instances[0]!.close();
    await expect(ready).rejects.toThrow(/pnpm dev:web/);
  });

  it("delivers events to subscribers", async () => {
    const { bridge, socket } = await connected();
    const received: unknown[] = [];
    const subscribed = bridge.subscribe((event) => received.push(event));
    socket.receive({ type: "subscribed" });
    const stop = await subscribed;
    const event = { kind: "thread", thread: {} };
    socket.receive({ type: "event", event });
    expect(received).toEqual([event]);
    stop();
    socket.receive({ type: "event", event });
    expect(received).toHaveLength(1);
    bridge.close();
  });
});
