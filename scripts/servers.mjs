#!/usr/bin/env node
// Runs disposable PostgreSQL and MySQL servers with the synthetic fixtures.
//
//   pnpm servers up      Start them, or keep the ones that already run.
//   pnpm servers down    Stop them and delete their data, passwords and certificates.
//   pnpm servers test    Start them if needed, then run the tests that need a server.
//                        Extra arguments go to `cargo test`.
//
// Needs Docker. Passwords are random for each start and are kept in .mirno/servers.

import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const FILES = join(root, ".mirno", "servers");
const DESCRIPTION = join(FILES, "servers.json");
const COMPOSE = join(root, "tests", "servers", "compose.yaml");
const ENGINES = { postgres: 5432, mysql: 3306 };

function fail(message) {
  process.stderr.write(`servers: ${message}\n`);
  process.exit(1);
}

function describe() {
  return existsSync(DESCRIPTION) ? JSON.parse(readFileSync(DESCRIPTION, "utf8")) : null;
}

function compose(args, options = {}) {
  const servers = describe();
  const result = spawnSync("docker", ["compose", "-f", COMPOSE, ...args], {
    cwd: root,
    encoding: "utf8",
    stdio: options.capture ? ["ignore", "pipe", "pipe"] : ["ignore", "inherit", "inherit"],
    env: {
      ...process.env,
      MIRNO_SERVER_FILES: FILES,
      MIRNO_PG_PASSWORD: servers?.postgres.admin.password ?? "unused",
      MIRNO_MYSQL_PASSWORD: servers?.mysql.admin.password ?? "unused",
    },
  });
  if (result.error) fail(`Docker could not be started (${result.error.code}). Is it installed?`);
  return result;
}

function publishedPorts() {
  const ports = {};
  for (const [engine, port] of Object.entries(ENGINES)) {
    const result = compose(["port", engine, String(port)], { capture: true });
    const published = Number(result.stdout?.trim().split(":").pop());
    if (result.status !== 0 || !published) return null;
    ports[engine] = published;
  }
  return ports;
}

function isRunning() {
  const servers = describe();
  if (!servers) return false;
  const ports = publishedPorts();
  return Boolean(ports) && Object.keys(ENGINES).every((e) => servers[e].port === ports[e]);
}

function down() {
  if (compose(["down", "--volumes", "--timeout", "2"]).status !== 0) fail("could not stop them");
  rmSync(FILES, { recursive: true, force: true });
}

function up() {
  if (isRunning()) {
    process.stderr.write("servers: already running\n");
    return;
  }
  down();
  const written = spawnSync(
    "cargo",
    ["run", "--quiet", "-p", "mirno-fixtures", "--", "servers", FILES],
    { cwd: root, stdio: ["ignore", "ignore", "inherit"] },
  );
  if (written.status !== 0) fail("the fixture files could not be written");
  if (compose(["up", "--detach", "--wait"]).status !== 0) {
    compose(["logs", "--tail", "40"]);
    fail("the servers did not become ready");
  }
  const ports = publishedPorts();
  if (!ports) fail("the servers have no published port");
  const servers = describe();
  for (const engine of Object.keys(ENGINES)) servers[engine].port = ports[engine];
  writeFileSync(DESCRIPTION, `${JSON.stringify(servers, null, 2)}\n`);
  process.stderr.write(
    `servers: PostgreSQL on localhost:${ports.postgres}, MySQL on localhost:${ports.mysql}\n`,
  );
}

function test(extra) {
  up();
  // These tests are marked ignored so that `cargo test` works without Docker.
  const args = extra.length > 0 ? extra : ["--workspace"];
  const split = args.indexOf("--");
  const [cargo, harness] = split < 0 ? [args, []] : [args.slice(0, split), args.slice(split + 1)];
  const result = spawnSync("cargo", ["test", ...cargo, "--", "--ignored", ...harness], {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, MIRNO_SERVERS: DESCRIPTION },
  });
  process.exit(result.status ?? 1);
}

const [command, ...rest] = process.argv.slice(2);
if (command === "up") up();
else if (command === "down") down();
else if (command === "test") test(rest);
else fail("use up, down or test");
