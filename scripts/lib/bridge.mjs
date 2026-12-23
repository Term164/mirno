// Starts the development bridge, which runs the real service for a browser or a test.

import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { createInterface } from "node:readline";

/** The bridge writes this to its log once it listens. */
const LISTENING = "MIRNO_BRIDGE_LISTENING ";
const START_TIMEOUT_MS = 30_000;

/**
 * Resolves once the bridge listens. The token is made here for each run and handed over in the
 * environment, so it is never in an address, an argument or a log line. `onLog` gets every other
 * line that the bridge writes.
 */
export async function startBridge(
  program,
  { origin, dataDir, port = 0, args = [], env = {}, onLog = () => {} },
) {
  const token = randomBytes(32).toString("hex");
  const child = spawn(
    program,
    ["--origin", origin, "--data-dir", dataDir, "--port", String(port), ...args],
    {
      env: { ...process.env, ...env, MIRNO_BRIDGE_TOKEN: token },
      stdio: ["ignore", "ignore", "pipe"],
    },
  );
  let late;
  const listening = new Promise((done, failed) => {
    late = setTimeout(
      () => failed(new Error("the bridge did not say where it listens")),
      START_TIMEOUT_MS,
    );
    child.once("error", (error) => failed(new Error(`could not start it: ${error.message}`)));
    child.once("exit", (code) => failed(new Error(`the bridge stopped (code ${code ?? "none"})`)));
    createInterface({ input: child.stderr }).on("line", (line) => {
      if (!line.startsWith(LISTENING)) return onLog(line);
      done(JSON.parse(line.slice(LISTENING.length)).port);
    });
  });
  try {
    return { child, token, url: `ws://127.0.0.1:${await listening}/ws` };
  } catch (error) {
    child.kill();
    throw error;
  } finally {
    clearTimeout(late);
  }
}

/** Asks a program to end and waits until it has. */
export async function ended(child) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const left = new Promise((done) => child.once("exit", done));
  child.kill();
  await left;
}
