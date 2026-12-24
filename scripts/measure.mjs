#!/usr/bin/env node
// Measures a release build on this computer: start, memory, first page, stopping and scrolling.
//
//   pnpm measure            everything
//   pnpm measure service    one part: service, scroll or app
//
// `app` starts the built app on the data of this person, looks, and quits it. It writes nothing
// there. `service` uses a folder of its own with the synthetic sample.

import { execFileSync, spawn } from "node:child_process";
import { existsSync, statSync } from "node:fs";
import { cpus, platform, release, totalmem } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { App } from "../tests/agents/harness.mjs";
import { ended } from "./lib/bridge.mjs";
import { defaults, root } from "./lib/project.mjs";

const RUNS = 10;
const STARTS = 5;
/** Without an answer for this long, the window has everything it asked for. */
const QUIET_MS = 700;
/** The web engine gives back what the start needed in the first 20 seconds. */
const SETTLED_MS = 25_000;
/** Long enough for a person to answer the question of the Keychain. */
const START_LIMIT_MS = 60_000;
const SCROLL_SECONDS = 8;
const FRAME_MS = 1000 / 60;
const SCROLL_PORT = 5188;

const releaseDir = join(root, "target", "release");
const bundle = join(releaseDir, "bundle", "macos", `${defaults.product.name}.app`);

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const run = (program, args) =>
  execFileSync(program, args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
const at = (values, share) =>
  [...values].sort((a, b) => a - b)[Math.min(values.length - 1, Math.floor(values.length * share))];
const ms = (value) => `${value < 10 ? value.toFixed(1) : Math.round(value)} ms`;
const mib = (bytes) => `${(bytes / 1024 / 1024).toFixed(0)} MiB`;
const spread = (values) =>
  `median ${ms(at(values, 0.5))}, slowest ${ms(Math.max(...values))} of ${values.length}`;
const report = (name, text) => console.log(`${name.padEnd(34)}${text}`);

/** What the system counts against a process. Pages shared with other programs are left out. */
function footprint(pid) {
  const text = run("footprint", ["-p", String(pid), "-f", "bytes"]);
  const [, now] = /phys_footprint: (\d+) B/.exec(text);
  const [, peak] = /phys_footprint_peak: (\d+) B/.exec(text);
  return { now: Number(now), peak: Number(peak) };
}

/* ---------- the service ---------- */

const numbers = (rows) =>
  `with recursive n(i) as (select 1 union all select i + 1 from n where i < ${rows})`;
const ROWS = 1_000_000;
const WIDE = `${numbers(ROWS)} select i as id, 'account ' || i as name, i * 7 % 1000 as score,
  'someone.' || i || '@example.test' as email, i % 2 as active from n`;
const ENDLESS = `${numbers(1e15)} select count(*) from n`;

async function measureService() {
  run("cargo", ["build", "--quiet", "--release", "-p", "mirno-bridge"]);
  const app = await App.start(join(releaseDir, "mirno-bridge"));
  try {
    const { artifact } = await app.request({
      kind: "createArtifact",
      connectionId: "con_lumen_production",
      threadId: null,
      title: "Measuring",
      sql: WIDE,
      params: [],
    });
    const start = (sql) =>
      app.request({ kind: "runArtifact", artifactId: artifact.id, sql, params: [] });
    const event = (queryId, ...kinds) =>
      app
        .next(
          (e) => e.kind === "query" && e.event.queryId === queryId && kinds.includes(e.event.kind),
          kinds.join(" or "),
        )
        .then((e) => e.event);

    /** Reads every page the way the window does, and says when the first one was there. */
    const read = async () => {
      const began = performance.now();
      const { queryId } = await start(WIDE);
      const { resultId } = await event(queryId, "started");
      let first = 0;
      for (;;) {
        const next = await event(queryId, "batch", "finished", "failed");
        if (next.kind === "failed") throw new Error(next.error.message);
        if (next.kind === "finished") {
          return { first, all: performance.now() - began, rows: next.summary.rows };
        }
        await app.request({ kind: "getPage", resultId, sequence: next.sequence });
        first ||= performance.now() - began;
        await app.request({ kind: "acknowledgeBatch", queryId, sequence: next.sequence });
      }
    };
    const stop = async () => {
      const { queryId } = await start(ENDLESS);
      await pause(100);
      const began = performance.now();
      const stopped = event(queryId, "cancelled", "failed", "finished");
      await app.request({ kind: "cancelQuery", queryId });
      const { kind, confirmed } = await stopped;
      if (kind !== "cancelled" || !confirmed) throw new Error(`the query ended as ${kind}`);
      return performance.now() - began;
    };

    const idle = footprint(app.pid).now;
    const reads = [];
    for (let i = 0; i < RUNS; i += 1) reads.push(await read());
    const stops = [];
    for (let i = 0; i < RUNS; i += 1) stops.push(await stop());
    report("First page (SQLite)", spread(reads.map((r) => r.first)));
    report(
      `All ${reads[0].rows.toLocaleString("en")} rows a run may keep`,
      spread(reads.map((r) => r.all)),
    );
    report("Stop a running query (SQLite)", spread(stops));
    report(
      "Memory of the service",
      `${mib(idle)} at rest, peak ${mib(footprint(app.pid).peak)} with ${RUNS} large results`,
    );
  } finally {
    await app.stop();
  }
}

/* ---------- scrolling ---------- */

async function measureScroll() {
  const vite = spawn("pnpm", ["exec", "vite", "--port", String(SCROLL_PORT), "--strictPort"], {
    cwd: join(root, "apps", "desktop"),
    stdio: "ignore",
    detached: true,
  });
  try {
    const page = `http://127.0.0.1:${SCROLL_PORT}/?fixture=components`;
    for (let tries = 0; ; tries += 1) {
      if (
        await fetch(page).then(
          (r) => r.ok,
          () => false,
        )
      )
        break;
      if (tries > 100) throw new Error("the page did not open");
      await pause(100);
    }
    const script = join(root, "scripts", "measure", "scroll.swift");
    const { frames, rows } = JSON.parse(run("swift", [script, page, String(SCROLL_SECONDS)]));
    // Half a frame late is still the next frame. Anything later was seen as a hitch.
    const late = frames.filter((time) => time > FRAME_MS * 1.5).length;
    report(
      "Scrolling one million rows",
      `median ${ms(at(frames, 0.5))} a frame, 99th percentile ${ms(at(frames, 0.99))}, ` +
        `${late} of ${frames.length} late, ${rows} rows in the page`,
    );
  } finally {
    process.kill(-vite.pid);
  }
}

/* ---------- the app ---------- */

const webProcesses = () => {
  try {
    return run("pgrep", ["-f", "com.apple.WebKit.(WebContent|GPU|Networking)"]).trim().split("\n");
  } catch {
    return [];
  }
};

async function startApp() {
  const others = new Set(webProcesses());
  const began = performance.now();
  const program = join(bundle, "Contents", "MacOS", "mirno-desktop");
  const child = spawn(program, [], {
    env: { ...process.env, MIRNO_LOG: "mirno_desktop=debug" },
    stdio: ["ignore", "ignore", "pipe"],
  });
  let served = 0;
  createInterface({ input: child.stderr }).on("line", (line) => {
    if (line.includes("answered the window")) served = performance.now();
  });
  while (!served || performance.now() - served < QUIET_MS) {
    if (child.exitCode !== null) throw new Error("The app ended. Is it open already?");
    if (performance.now() - began > START_LIMIT_MS) {
      await ended(child);
      throw new Error(
        "The window got no answers. A new build has to be allowed to use the Keychain.",
      );
    }
    await pause(20);
  }
  return { child, usable: served - began, web: () => webProcesses().filter((p) => !others.has(p)) };
}

async function measureApp() {
  if (!existsSync(bundle)) throw new Error("Build the app first: pnpm build:release");
  const starts = [];
  for (let i = 0; i < STARTS; i += 1) {
    const { child, usable, web } = await startApp();
    starts.push(usable);
    if (i === STARTS - 1) {
      await pause(SETTLED_MS);
      const parts = [child.pid, ...web()].map((pid) => footprint(pid));
      const sum = (key) => parts.reduce((total, part) => total + part[key], 0);
      report(
        "Memory of the app at rest",
        `${mib(sum("now"))} in ${parts.length} processes, peak ${mib(sum("peak"))}`,
      );
    }
    await ended(child);
    await pause(500);
  }
  report("Start to a filled window", `first ${ms(starts[0])}, then ${spread(starts.slice(1))}`);
  const size = Number(run("du", ["-sk", bundle]).split("\t")[0]) * 1024;
  const archive = join(releaseDir, "bundle", "measure.zip");
  run("ditto", ["-c", "-k", "--keepParent", bundle, archive]);
  report("Size of the app", `${mib(size)}, ${mib(statSync(archive).size)} as an archive`);
  run("rm", [archive]);
}

const PARTS = { service: measureService, scroll: measureScroll, app: measureApp };
const wanted = process.argv.slice(2);
const unknown = wanted.find((name) => !(name in PARTS));
if (platform() !== "darwin" || unknown) {
  console.error(
    unknown
      ? `There is no part called ${unknown}. Use ${Object.keys(PARTS).join(", ")}.`
      : "The programs this uses to look at memory and frames are part of macOS.",
  );
  process.exit(1);
}
console.log(`${cpus()[0].model}, ${mib(totalmem())} of memory, Darwin ${release()}\n`);
// One after the other. Together they would slow each other down.
for (const name of wanted.length > 0 ? wanted : Object.keys(PARTS)) await PARTS[name]();
