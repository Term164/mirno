import { defaults, type ClientStart, type PairedClient } from "@mirno/contracts";

/** Whether a paired program is connected, in words. */
export function connectedText(client: PairedClient): string {
  if (client.sessions === 0) return "Not connected";
  return client.sessions === 1 ? "Connected" : `${client.sessions} connections open`;
}

const PLAIN = /^[\w@%+=:,./-]+$/;

/** One word of a shell command, quoted when a shell would read it in another way. */
function word(text: string): string {
  return PLAIN.test(text) ? text : `'${text.replaceAll("'", "'\\''")}'`;
}

/** What starts Mirno's MCP server for a program, as one line for a shell. */
export function startCommand(start: ClientStart): string {
  return [start.program, ...start.arguments].map(word).join(" ");
}

/** The same as the entry most MCP hosts take in their settings file. */
export function startConfig(start: ClientStart): string {
  const entry = { command: start.program, args: start.arguments };
  return JSON.stringify({ mcpServers: { [defaults.product.slug]: entry } }, null, 2);
}
