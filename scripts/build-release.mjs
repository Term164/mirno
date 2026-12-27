#!/usr/bin/env node
// Builds what people install: a disk image on macOS, and a setup program on Windows.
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
const onWindows = process.platform === "win32";
const bundles = join(root, "target", "release", "bundle");
const app = join(bundles, "macos", `${defaults.product.name}.app`);

/** Folders of the person who builds do not belong in what others install. */
const rustFlags = [
  `--remap-path-prefix=${homedir()}=~`,
  `--remap-path-prefix=${root}=${defaults.product.slug}`,
  // Leaves out the list of object files, which names folders too.
  ...(onMac ? ["-Clink-arg=-Wl,-S"] : []),
  // Nobody has to install a library of Microsoft first, and the program names no folder.
  ...(onWindows ? ["-Ctarget-feature=+crt-static", "-Clink-arg=/PDBALTPATH:%_PDB%"] : []),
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
    // On Windows pnpm is a batch file, which only a shell starts.
    shell: onWindows,
    env: {
      ...process.env,
      CARGO_ENCODED_RUSTFLAGS: rustFlags.join("\x1f"),
      // Tauri has a way of its own to leave that library out, for its own program only.
      STATIC_VCRUNTIME: "false",
    },
  },
);
if (built.status !== 0) fail("the app could not be built");

/** The one file of this kind that was built. */
function only(folder, ending) {
  const found = readdirSync(join(bundles, folder)).filter((name) => name.endsWith(ending));
  if (found.length !== 1) fail(`one ${ending} file was expected, not ${found.length}`);
  return join(bundles, folder, found[0]);
}

/** Folders of whoever built it stand in no program. */
function checkPrograms(folder, names) {
  for (const name of names) {
    const program = readFileSync(join(folder, name));
    if (program.includes(homedir())) fail(`${name} contains the path of your home folder`);
    if (program.includes("VCRUNTIME140")) fail(`${name} needs a library that Windows lacks`);
  }
}

if (onWindows) {
  checkPrograms(join(root, "target", "release"), ["mirno-desktop.exe", "mirno-mcp.exe"]);
  process.stdout.write(`${only("nsis", ".exe")}\n`);
  process.exit(0);
}
if (!onMac) process.exit(0);

const run = (command, ...args) => spawnSync(command, args, { encoding: "utf8" });

const sealed = run("codesign", "--verify", "--deep", "--strict", app);
if (sealed.status !== 0) fail(`the signature does not fit the app\n${sealed.stderr}`);

const programs = join(app, "Contents", "MacOS");
checkPrograms(programs, readdirSync(programs));

const image = only("dmg", ".dmg");
// Tauri has Apple check the app, and leaves out the disk image around it.
const { APPLE_API_ISSUER: issuer, APPLE_API_KEY: id, APPLE_API_KEY_PATH: key } = process.env;
if (issuer && id && key) {
  const login = ["--key", key, "--key-id", id, "--issuer", issuer];
  const checked = run("xcrun", "notarytool", "submit", image, "--wait", ...login);
  if (checked.status !== 0 || !checked.stdout.includes("status: Accepted"))
    fail(`Apple did not accept the disk image\n${checked.stdout}${checked.stderr}`);
  if (run("xcrun", "stapler", "staple", image).status !== 0)
    fail("the approval of Apple could not be put into the disk image");
}

const opens = ["--assess", "--type", "open", "--context", "context:primary-signature"];
const accepted =
  run("spctl", "--assess", "--type", "execute", app).status === 0 &&
  run("spctl", ...opens, image).status === 0;
process.stdout.write(
  `${image}\n${
    accepted
      ? "macOS accepts the download."
      : "macOS will refuse the download, because Apple has not checked it."
  }\n`,
);
