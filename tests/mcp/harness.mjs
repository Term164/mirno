// A minimal MCP client over stdio: newline-delimited JSON-RPC, no SDK.
// It drives the real `mirno-mcp` binary so the tests see exactly what a host sees.

import { JsonLines } from "../lib/json-lines.mjs";

export const UI_EXTENSION = "io.modelcontextprotocol/ui";
export const UI_MIME = "text/html;profile=mcp-app";
export const UI_URI = "ui://mirno/result.html";
export const TICKET_META_KEY = "mirno/ticket";
export const PAGE_META_KEY = "mirno/page";

const ANSWER_TIMEOUT_MS = 10_000;

export class McpProcess extends JsonLines {
  /** The id of the request sent last, to cancel it. */
  lastId = 0;

  constructor(program, args = []) {
    super(program, args);
  }

  notify(method, params) {
    this.send({ jsonrpc: "2.0", method, params });
  }

  /** Resolves with the full JSON-RPC response, result or error. */
  request(method, params, timeoutMs = ANSWER_TIMEOUT_MS) {
    this.lastId += 1;
    const id = this.lastId;
    return this.ask(id, { jsonrpc: "2.0", id, method, params }, timeoutMs);
  }

  /** Runs the handshake. `ui` offers MCP Apps the way a supporting host does. */
  async initialize({ ui = false, protocolVersion = "2025-11-25", extensions } = {}) {
    const capabilities = {};
    if (ui) capabilities.extensions = { [UI_EXTENSION]: { mimeTypes: [UI_MIME] } };
    if (extensions) capabilities.extensions = extensions;
    const response = await this.request("initialize", {
      protocolVersion,
      capabilities,
      clientInfo: { name: "mirno-test-client", version: "0.0.0" },
    });
    if (response.error) throw new Error(`initialize failed: ${JSON.stringify(response.error)}`);
    this.notify("notifications/initialized");
    return response.result;
  }

  callTool(name, args) {
    return this.request("tools/call", { name, arguments: args });
  }
}

/** All strings anywhere in a JSON value. */
export function strings(value, found = []) {
  if (typeof value === "string") found.push(value);
  else if (Array.isArray(value)) for (const item of value) strings(item, found);
  else if (value && typeof value === "object")
    for (const item of Object.values(value)) strings(item, found);
  return found;
}
