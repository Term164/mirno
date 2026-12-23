import { describe, expect, it } from "vitest";
import type { SetupRequest, SetupResponseEnvelope } from "@mirno/contracts";
import { BridgeSetupTransport } from "./setup-bridge";

class FakeSocket {
  static instances: FakeSocket[] = [];
  sent: Record<string, unknown>[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((message: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;

  constructor(readonly url: string) {
    FakeSocket.instances.push(this);
  }
  send(data: string): void {
    this.sent.push(JSON.parse(data) as Record<string, unknown>);
  }
  close(): void {
    this.onclose?.();
  }
  receive(message: unknown): void {
    this.onmessage?.({ data: JSON.stringify(message) });
  }
}

const TOKEN = "t".repeat(40);
const SECRET = "a-password-that-must-not-leak";

async function connected() {
  FakeSocket.instances = [];
  const transport = new BridgeSetupTransport({
    url: "ws://127.0.0.1:1/ws",
    token: TOKEN,
    socket: FakeSocket as unknown as new (url: string) => WebSocket,
    reconnectDelaysMs: [1],
  });
  const ready = transport.connect();
  const socket = FakeSocket.instances[0]!;
  socket.onopen?.();
  socket.receive({ type: "ready" });
  await ready;
  return { transport, socket };
}

describe("BridgeSetupTransport", () => {
  it("says it is the setup surface and keeps the token out of the url", async () => {
    const { socket } = await connected();
    expect(socket.sent[0]).toEqual({ type: "hello", token: TOKEN, surface: "setup" });
    expect(socket.url).not.toContain(TOKEN);
  });

  it("sends only setupRequest messages and answers with the matching response", async () => {
    const { transport, socket } = await connected();
    const request: SetupRequest = { kind: "chooseFile", purpose: "sqliteFile" };
    const outcome = transport.send(request);
    const message = socket.sent[1] as { type: string; envelope: { requestId: string } };
    expect(message.type).toBe("setupRequest");
    expect(Object.keys(message).sort()).toEqual(["envelope", "type"]);
    const reply: SetupResponseEnvelope = {
      protocol: 1,
      requestId: message.envelope.requestId,
      outcome: { kind: "ok", response: { kind: "chooseFile", path: null } },
    };
    socket.receive({ type: "setupResponse", envelope: reply });
    await expect(outcome).resolves.toEqual(reply.outcome);
    expect(socket.sent.every((m) => m["type"] === "hello" || m["type"] === "setupRequest")).toBe(
      true,
    );
  });

  it("fails pending requests when the link drops and never sends them again", async () => {
    const { transport, socket } = await connected();
    const pending = transport.send({ kind: "chooseFile", purpose: "caFile" });
    socket.close();
    const outcome = await pending;
    expect(outcome.kind === "error" && outcome.error.code).toBe("DISCONNECTED");
    await new Promise((r) => setTimeout(r, 10));
    const next = FakeSocket.instances[1]!;
    next.onopen?.();
    next.receive({ type: "ready" });
    expect(next.sent).toEqual([{ type: "hello", token: TOKEN, surface: "setup" }]);
    transport.close();
  });

  it("puts a secret only in the message body", async () => {
    const { transport, socket } = await connected();
    void transport.send({
      kind: "checkDraft",
      draft: {} as never,
      secrets: {
        password: { kind: "set", value: SECRET },
        changePassword: { kind: "set", value: SECRET },
        sshPassphrase: { kind: "keep" },
      },
    });
    expect(socket.url).not.toContain(SECRET);
    expect(JSON.stringify(socket.sent[0])).not.toContain(SECRET);
    transport.close();
  });
});

describe("the transports stay apart", () => {
  const sources = import.meta.glob<string>("./*.ts", {
    query: "?raw",
    import: "default",
    eager: true,
  });
  const read = (name: string) => {
    const text = sources[`./${name}`];
    if (text === undefined) throw new Error(`${name} was not found`);
    return text;
  };

  it("keeps setup and review requests out of the main window's transport", () => {
    for (const file of ["bridge.ts", "tauri.ts", "index.ts", "shared.ts"]) {
      const text = read(file);
      expect(text, file).not.toMatch(/setup_request|setupRequest|SetupTransport/);
      expect(text, file).not.toMatch(/review_request|reviewRequest|ReviewTransport/);
    }
  });

  it("keeps ordinary requests and events out of the setup and the review transport", () => {
    for (const file of [
      "setup-bridge.ts",
      "setup-tauri.ts",
      "setup.ts",
      "review-bridge.ts",
      "review-tauri.ts",
      "review.ts",
      "surface-bridge.ts",
    ]) {
      const text = read(file);
      expect(text, file).not.toMatch(/invoke\(\s*["'](request|subscribe)["']/);
      expect(text, file).not.toMatch(/type:\s*["'](request|subscribe)["']/);
      expect(text, file).not.toMatch(/from ["']\.\/(bridge|tauri|index)["']/);
    }
  });
});
