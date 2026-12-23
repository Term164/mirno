import { describe, expect, it } from "vitest";
import type { Request, SetupRequest, Transport } from "@mirno/contracts";
import { BridgeSetupTransport } from "./setup-bridge";
import { BridgeTransport } from "./bridge";
import type { SetupTransport } from "../setup/client";

class FakeSocket {
  static last: FakeSocket | null = null;
  sent: Record<string, unknown>[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((message: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.last = this;
  }
  send(data: string): void {
    this.sent.push(JSON.parse(data) as Record<string, unknown>);
  }
  close(): void {
    this.onclose?.();
  }
}

const socket = FakeSocket as unknown as new (url: string) => WebSocket;
const settings = { url: "ws://127.0.0.1:1/ws", token: "t".repeat(40), socket };

async function ready<T extends { connect(): Promise<void> }>(transport: T): Promise<FakeSocket> {
  const first = transport.connect();
  const link = FakeSocket.last!;
  link.onopen?.();
  link.onmessage?.({ data: JSON.stringify({ type: "ready" }) });
  await first;
  return link;
}

const setupRequest: SetupRequest = { kind: "createProject", name: "x" };
const ordinaryRequest: Request = { kind: "bootstrap" };

describe("the ordinary and the setup surface are different types", () => {
  it("refuses a request of the other surface at compile time", () => {
    // Never called: svelte-check fails if one of these lines stops being an error.
    const crossings = (ordinary: Transport, setup: SetupTransport): void => {
      // @ts-expect-error A setup request is not an ordinary request.
      void ordinary.send(setupRequest);
      // @ts-expect-error An ordinary request is not a setup request.
      void setup.send(ordinaryRequest);
    };
    expect(crossings).toBeTypeOf("function");
  });

  it("sends a request as `request` and a setup request as `setupRequest`, on separate sockets", async () => {
    const ordinary = new BridgeTransport(settings);
    const first = await ready(ordinary);
    void ordinary.send(ordinaryRequest);
    expect(first.sent.map((m) => m["type"])).toEqual(["hello", "request"]);
    expect(first.sent[0]).not.toHaveProperty("surface");

    const setup = new BridgeSetupTransport(settings);
    const second = await ready(setup);
    void setup.send(setupRequest);
    expect(second.sent.map((m) => m["type"])).toEqual(["hello", "setupRequest"]);
    expect(second.sent[0]).toMatchObject({ surface: "setup" });
  });
});
