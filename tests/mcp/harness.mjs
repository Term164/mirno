// A minimal MCP client over stdio: newline-delimited JSON-RPC, no SDK.
// It drives the real `mirno-mcp` binary so the tests see exactly what a host sees.

import { execFileSync, spawn } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

export const UI_EXTENSION = "io.modelcontextprotocol/ui";
export const UI_MIME = "text/html;profile=mcp-app";
export const UI_URI = "ui://mirno/result.html";
export const TICKET_META_KEY = "mirno/ticket";
export const PAGE_META_KEY = "mirno/page";

/** Path to the binary: MIRNO_MCP_BIN, or a fresh debug build. */
export function binaryPath() {
  const fromEnv = process.env.MIRNO_MCP_BIN;
  if (fromEnv) {
    if (!existsSync(fromEnv)) throw new Error(`MIRNO_MCP_BIN does not exist: ${fromEnv}`);
    return fromEnv;
  }
  execFileSync("cargo", ["build", "-p", "mirno-mcp", "--quiet"], { cwd: root, stdio: "inherit" });
  const metadata = JSON.parse(
    execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
      cwd: root,
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    }),
  );
  const binary = path.join(metadata.target_directory, "debug", "mirno-mcp");
  if (!existsSync(binary)) throw new Error(`Build finished but ${binary} is missing.`);
  return binary;
}

export class McpProcess {
  #child;
  #buffer = "";
  #nextId = 1;
  #waiters = new Map();
  /** Every line the server wrote to standard output, as received. */
  stdoutLines = [];
  stderr = "";
  exit;

  constructor(binary, args = []) {
    this.#child = spawn(binary, args, { stdio: ["pipe", "pipe", "pipe"] });
    this.exit = new Promise((resolve) =>
      this.#child.once("close", (code, signal) => resolve({ code, signal })),
    );
    this.#child.stdout.setEncoding("utf8");
    this.#child.stderr.setEncoding("utf8");
    this.#child.stdout.on("data", (chunk) => this.#onData(chunk));
    this.#child.stderr.on("data", (chunk) => {
      this.stderr += chunk;
    });
  }

  #onData(chunk) {
    this.#buffer += chunk;
    let index;
    while ((index = this.#buffer.indexOf("\n")) >= 0) {
      const line = this.#buffer.slice(0, index);
      this.#buffer = this.#buffer.slice(index + 1);
      if (line.trim() === "") continue;
      this.stdoutLines.push(line);
      let message;
      try {
        message = JSON.parse(line);
      } catch {
        continue;
      }
      if (message.id !== undefined && this.#waiters.has(message.id)) {
        const { resolve } = this.#waiters.get(message.id);
        this.#waiters.delete(message.id);
        resolve(message);
      }
    }
  }

  /** Sends a raw line, for malformed input. */
  sendRaw(text) {
    this.#child.stdin.write(`${text}\n`);
  }

  notify(method, params) {
    this.sendRaw(
      JSON.stringify({ jsonrpc: "2.0", method, ...(params === undefined ? {} : { params }) }),
    );
  }

  /** The id of the request sent last, to cancel it. */
  get lastId() {
    return this.#nextId - 1;
  }

  /** Resolves with the full JSON-RPC response, result or error. */
  request(method, params, timeoutMs = 10_000) {
    const id = this.#nextId++;
    const promise = new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.#waiters.delete(id);
        reject(new Error(`No answer to ${method} after ${timeoutMs} ms. stderr: ${this.stderr}`));
      }, timeoutMs);
      this.#waiters.set(id, {
        resolve: (message) => {
          clearTimeout(timer);
          resolve(message);
        },
      });
    });
    this.sendRaw(
      JSON.stringify({ jsonrpc: "2.0", id, method, ...(params === undefined ? {} : { params }) }),
    );
    return promise;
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

  async callTool(name, args) {
    const response = await this.request("tools/call", {
      name,
      ...(args === undefined ? {} : { arguments: args }),
    });
    return response;
  }

  /** Ends the session and returns how the process exited. */
  async close() {
    this.#child.stdin.end();
    const timer = setTimeout(() => this.#child.kill("SIGKILL"), 3000);
    const result = await this.exit;
    clearTimeout(timer);
    return result;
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
