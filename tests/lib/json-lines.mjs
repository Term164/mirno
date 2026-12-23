// A program that takes and gives one JSON value per line, spoken to from a test.

import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const ANSWER_TIMEOUT_MS = 60_000;
const END_TIMEOUT_MS = 3000;

export class JsonLines {
  #child;
  #waiting = new Map();
  /** Every line of its standard output, as received. */
  lines = [];
  stderr = "";
  /** Resolves with how it ended. */
  exit;

  /**
   * `idOf` finds the request that a message answers. A message that answers none goes to `onOther`.
   */
  constructor(program, args, { idOf = ({ id }) => id, onOther = () => {}, ...options } = {}) {
    this.#child = spawn(program, args, { ...options, stdio: "pipe" });
    this.exit = new Promise((done) =>
      this.#child.once("close", (code, signal) => done({ code, signal })),
    );
    this.exit.then(({ code }) => {
      for (const { failed } of this.#waiting.values())
        failed(new Error(`it ended (code ${code}). stderr: ${this.stderr}`));
    });
    // A program that has ended takes nothing more. The request that hears of it fails above.
    this.#child.stdin.on("error", () => {});
    this.#child.stderr.setEncoding("utf8").on("data", (text) => (this.stderr += text));
    createInterface({ input: this.#child.stdout }).on("line", (line) => {
      if (line.trim() === "") return;
      this.lines.push(line);
      let message;
      try {
        message = JSON.parse(line);
      } catch {
        return;
      }
      const waiting = this.#waiting.get(idOf(message));
      if (waiting) waiting.done(message);
      else onOther(message);
    });
  }

  write(text) {
    this.#child.stdin.write(`${text}\n`);
  }

  send(message) {
    this.write(JSON.stringify(message));
  }

  /** Sends a request and resolves with the message that answers it. */
  async ask(id, message, timeoutMs = ANSWER_TIMEOUT_MS) {
    let late;
    const answer = new Promise((done, failed) => {
      this.#waiting.set(id, { done, failed });
      late = setTimeout(
        () => failed(new Error(`no answer after ${timeoutMs} ms. stderr: ${this.stderr}`)),
        timeoutMs,
      );
    });
    this.send(message);
    try {
      return await answer;
    } catch (error) {
      throw new Error(`${JSON.stringify(message).slice(0, 200)}: ${error.message}`);
    } finally {
      clearTimeout(late);
      this.#waiting.delete(id);
    }
  }

  /** Says that nothing more comes, and returns how the program ended. */
  async close() {
    this.#child.stdin.end();
    const late = setTimeout(() => this.#child.kill("SIGKILL"), END_TIMEOUT_MS);
    const result = await this.exit;
    clearTimeout(late);
    return result;
  }
}
