#!/usr/bin/env node
// Builds what people install: the app, and on macOS the disk image it comes in.
//
//   pnpm build:release
//
// Without a certificate the app gets a signature that names nobody. macOS then opens it on the
// computer that built it, and refuses a downloaded copy until its owner allows it in the settings.
// For a download, set what Tauri reads: APPLE_SIGNING_IDENTITY, and for the check by Apple
// APPLE_API_ISSUER, APPLE_API_KEY and APPLE_API_KEY_PATH. See docs/releasing.md.

import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { defaults, failAs, root } from "./lib/project.mjs";

const fail = failAs("build:release");
const onMac = process.platform === "darwin";
const bundles = join(root, "target", "release", "bundle");
const app = join(bundles, "macos", `${defaults.product.name}.app`);

/** Folders of the person who builds do not belong in what others install. */
const rustFlags = [
  `--remap-path-prefix=${homedir()}=~`,
  `--remap-path-prefix=${root}=${defaults.product.slug}`,
  // Leaves out the list of object files, which names folders too.
  ...(onMac ? ["-Clink-arg=-Wl,-S"] : []),
];

// An older download must not be taken for this one.
rmSync(bundles, { recursive: true, force: true });
const built = spawnSync(
  "pnpm",
  [
    ...["exec", "tauri", "build", "--config", "src-tauri/tauri.bundle.conf.json"],
    // The sample projects and the simulated agent are for development.
    ...["--", "--no-default-features"],
  ],
  {
    cwd: join(root, "apps", "desktop"),
    stdio: "inherit",
    env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: rustFlags.join("\x1f") },
  },
);
if (built.status !== 0) fail("the app could not be built");
if (!onMac) process.exit(0);

const run = (command, ...args) => spawnSync(command, args, { encoding: "utf8" });

const sealed = run("codesign", "--verify", "--deep", "--strict", app);
if (sealed.status !== 0) fail(`the signature does not fit the app\n${sealed.stderr}`);

const programs = join(app, "Contents", "MacOS");
for (const name of readdirSync(programs))
  if (readFileSync(join(programs, name)).includes(homedir()))
    fail(`${name} contains the path of your home folder`);

const images = readdirSync(join(bundles, "dmg")).filter((name) => name.endsWith(".dmg"));
if (images.length !== 1) fail(`one disk image was expected, not ${images.length}`);

const image = join(bundles, "dmg", images[0]);
const accepted = run("spctl", "--assess", "--type", "execute", app).status === 0;
process.stdout.write(
  `${image}\n${
    accepted
      ? "macOS accepts the app when it is downloaded."
      : "macOS will refuse this app when it is downloaded, because Apple has not checked it."
  }\n`,
);
