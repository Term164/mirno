/**
 * The View side of the MCP Apps protocol (spec 2026-01-26, extension `io.modelcontextprotocol/ui`).
 *
 * JSON-RPC 2.0 over `postMessage` with the parent window. The official `App` class pulls in a
 * schema library and the MCP client, which is about 260 KB before the view itself, so this
 * implements the small subset a read-only view needs:
 *
 * - `ui/initialize` request, then the `ui/notifications/initialized` notification
 * - `ui/notifications/tool-input`, `tool-result`, `tool-cancelled`, `host-context-changed`
 * - `ui/resource-teardown` and `ping` requests from the host, answered with `{}`
 * - `ui/notifications/size-changed` to the host
 *
 * It sends nothing else. There is no tool call, link, message or model-context request.
 */

export const PROTOCOL_VERSION = "2026-01-26";

export interface HostContext {
  theme?: "light" | "dark";
  locale?: string;
  timeZone?: string;
  displayMode?: "inline" | "fullscreen" | "pip";
  containerDimensions?: Record<string, number>;
  platform?: "web" | "desktop" | "mobile";
  [key: string]: unknown;
}

export interface InitializeResult {
  protocolVersion: string;
  hostInfo?: { name?: string; version?: string };
  hostCapabilities?: Record<string, unknown>;
  hostContext?: HostContext;
}

export interface BridgeHandlers {
  onToolInput?: (args: Record<string, unknown>) => void;
  onToolResult: (result: unknown) => void;
  onToolCancelled?: (reason: string | null) => void;
  onHostContext: (context: HostContext) => void;
  /** Runs before the host removes the view. The host waits for this to finish. */
  onTeardown?: (reason: string | null) => void | Promise<void>;
}

export interface BridgeOptions {
  /** The window that hosts this view. Messages from any other source are dropped. */
  host: Window;
  /** The window this code runs in. */
  self: Window;
  appInfo: { name: string; version: string };
  handlers: BridgeHandlers;
  /** How long to wait for the host to answer `ui/initialize`. */
  initializeTimeoutMs: number;
}

interface RpcMessage {
  jsonrpc: "2.0";
  id?: string | number;
  method?: string;
  params?: unknown;
  result?: unknown;
  error?: { code: number; message: string };
}

function isRpc(data: unknown): data is RpcMessage {
  return typeof data === "object" && data !== null && (data as RpcMessage).jsonrpc === "2.0";
}

function asRecord(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

export class HostBridge {
  #nextId = 1;
  #pending = new Map<
    number | string,
    { resolve: (value: unknown) => void; reject: (error: Error) => void }
  >();
  #context: HostContext = {};
  #listener: ((event: MessageEvent) => void) | null = null;
  readonly #options: BridgeOptions;

  constructor(options: BridgeOptions) {
    this.#options = options;
  }

  get context(): HostContext {
    return this.#context;
  }

  /** Starts listening, performs the handshake and reports the host's context. */
  async connect(): Promise<InitializeResult> {
    const { self } = this.#options;
    this.#listener = (event) => this.#receive(event);
    self.addEventListener("message", this.#listener);
    try {
      const result = (await this.#request(
        "ui/initialize",
        {
          appInfo: this.#options.appInfo,
          appCapabilities: { availableDisplayModes: ["inline"] },
          protocolVersion: PROTOCOL_VERSION,
        },
        this.#options.initializeTimeoutMs,
      )) as InitializeResult | undefined;
      if (typeof result !== "object" || result === null) {
        throw new Error("The host sent an invalid initialize result.");
      }
      this.#context = { ...asRecord(result.hostContext) };
      this.#notify("ui/notifications/initialized", {});
      this.#options.handlers.onHostContext(this.#context);
      return result;
    } catch (error) {
      this.close();
      throw error;
    }
  }

  sendSizeChanged(width: number, height: number): void {
    this.#notify("ui/notifications/size-changed", { width, height });
  }

  close(): void {
    if (this.#listener !== null) {
      this.#options.self.removeEventListener("message", this.#listener);
      this.#listener = null;
    }
    for (const waiter of this.#pending.values()) waiter.reject(new Error("The view was closed."));
    this.#pending.clear();
  }

  #post(message: RpcMessage): void {
    this.#options.host.postMessage(message, "*");
  }

  #notify(method: string, params: unknown): void {
    this.#post({ jsonrpc: "2.0", method, params });
  }

  #request(method: string, params: unknown, timeoutMs: number): Promise<unknown> {
    const id = this.#nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.#pending.delete(id);
        reject(new Error("The host did not answer."));
      }, timeoutMs);
      this.#pending.set(id, {
        resolve: (value) => {
          clearTimeout(timer);
          resolve(value);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      this.#post({ jsonrpc: "2.0", id, method, params });
    });
  }

  #receive(event: MessageEvent): void {
    if (event.source !== this.#options.host) return;
    const data: unknown = event.data;
    if (!isRpc(data)) return;
    if (data.method === undefined) {
      this.#settle(data);
    } else if (data.id === undefined) {
      this.#notification(data.method, asRecord(data.params));
    } else {
      void this.#serve(data.id, data.method, asRecord(data.params));
    }
  }

  #settle(message: RpcMessage): void {
    if (message.id === undefined) return;
    const waiter = this.#pending.get(message.id);
    if (waiter === undefined) return;
    this.#pending.delete(message.id);
    if (message.error !== undefined) {
      waiter.reject(new Error(message.error.message));
    } else {
      waiter.resolve(message.result);
    }
  }

  #notification(method: string, params: Record<string, unknown>): void {
    const { handlers } = this.#options;
    switch (method) {
      case "ui/notifications/tool-input":
        handlers.onToolInput?.(asRecord(params["arguments"]));
        return;
      case "ui/notifications/tool-result":
        handlers.onToolResult(params);
        return;
      case "ui/notifications/tool-cancelled":
        handlers.onToolCancelled?.(typeof params["reason"] === "string" ? params["reason"] : null);
        return;
      case "ui/notifications/host-context-changed":
        // Partial update. Merge with what the host sent before.
        this.#context = { ...this.#context, ...params };
        handlers.onHostContext(this.#context);
        return;
      default:
        // tool-input-partial and anything newer are not needed here.
        return;
    }
  }

  async #serve(
    id: string | number,
    method: string,
    params: Record<string, unknown>,
  ): Promise<void> {
    switch (method) {
      case "ping":
        this.#post({ jsonrpc: "2.0", id, result: {} });
        return;
      case "ui/resource-teardown":
        try {
          await this.#options.handlers.onTeardown?.(
            typeof params["reason"] === "string" ? params["reason"] : null,
          );
          this.#post({ jsonrpc: "2.0", id, result: {} });
        } catch {
          this.#post({ jsonrpc: "2.0", id, error: { code: -32000, message: "Teardown error" } });
        }
        return;
      default:
        this.#post({
          jsonrpc: "2.0",
          id,
          error: { code: -32601, message: `Method not found: ${method}` },
        });
    }
  }
}
