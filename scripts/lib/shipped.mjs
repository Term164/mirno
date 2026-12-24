// Finds the packages of others that end up inside the programs and windows.

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { root } from "./project.mjs";

const LICENSE_FILE = /^(un)?licen[cs]e|^copying|^copyright/i;
const NOTICE_FILE = /^notice/i;

/** The license texts and notices in a folder, and in a folder of licenses inside it. */
function textsIn(folder) {
  const found = [];
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) {
      if (LICENSE_FILE.test(entry.name))
        for (const inner of readdirSync(path, { withFileTypes: true }))
          if (inner.isFile()) found.push({ name: inner.name, path: join(path, inner.name) });
    } else if (LICENSE_FILE.test(entry.name) || NOTICE_FILE.test(entry.name)) {
      found.push({ name: entry.name, path });
    }
  }
  return found
    .sort((a, b) => (a.name < b.name ? -1 : 1))
    .map(({ name, path }) => ({
      name,
      notice: NOTICE_FILE.test(name),
      text: readFileSync(path, "utf8"),
    }));
}

const byName = (a, b) =>
  a.name === b.name ? (a.version < b.version ? -1 : 1) : a.name < b.name ? -1 : 1;

const cargo = (...args) =>
  execFileSync("cargo", args, { cwd: root, encoding: "utf8", maxBuffer: 2 ** 28 });

/** The crates of others in any of the programs on any of the systems. */
export function shippedCrates({ crates, targets }) {
  const { packages } = JSON.parse(cargo("metadata", "--locked", "--format-version", "1"));
  const known = new Map(packages.map((p) => [`${p.name} v${p.version}`, p]));
  const features = new Map();
  for (const program of crates) {
    for (const target of targets) {
      const tree = cargo(
        ...["tree", "--locked", "-p", program, "-e", "normal", "--target", target],
        ...["--prefix", "none", "--no-dedupe", "-f", "{p}|{f}"],
      );
      for (const line of new Set(tree.split("\n").filter(Boolean))) {
        const [label, enabled] = line.split("|");
        const id = label.split(" ").slice(0, 2).join(" ");
        const all = features.get(id) ?? new Set();
        for (const feature of enabled.split(",").filter(Boolean)) all.add(feature);
        features.set(id, all);
      }
    }
  }
  return [...features]
    .map(([id, enabled]) => ({ from: known.get(id), enabled }))
    .filter(({ from }) => from.source !== null)
    .map(({ from, enabled }) => ({
      name: from.name,
      version: from.version,
      license: from.license,
      url: from.repository ?? `https://crates.io/crates/${from.name}`,
      source: `https://crates.io/crates/${from.name}/${from.version}`,
      features: enabled,
      texts: textsIn(dirname(from.manifest_path)),
    }))
    .sort(byName);
}

/** The package that a file belongs to. A folder without a name and a version is only a part of one. */
function packageOf(file) {
  for (let folder = dirname(file); folder !== dirname(folder); folder = dirname(folder)) {
    const manifest = join(folder, "package.json");
    if (!existsSync(manifest)) continue;
    const { name, version, license, repository, homepage } = JSON.parse(
      readFileSync(manifest, "utf8"),
    );
    if (name && version) return { folder, name, version, license, repository, homepage };
  }
  throw new Error(`${file} is in no package`);
}

const address = (repository) =>
  (typeof repository === "string" ? repository : repository?.url)
    ?.replace(/^git\+/, "")
    .replace(/\.git$/, "");

/** The packages of others whose code, styles or fonts are in one of the windows. */
export async function shippedPackages({ windows }) {
  const files = new Set();
  const collect = (folder) => ({
    name: "mirno-collect-shipped",
    generateBundle(_options, bundle) {
      for (const file of Object.values(bundle)) {
        if (file.type === "chunk")
          for (const module of Object.keys(file.modules)) files.add(module);
        else for (const name of file.originalFileNames) files.add(resolve(folder, name));
      }
    },
  });
  // A stylesheet that another one imports is in no list of modules. Its rules say where they are from.
  const collectStyles = {
    postcssPlugin: "mirno-collect-shipped",
    OnceExit: (sheet) => sheet.walk(({ source }) => void files.add(source?.input.file ?? "")),
  };
  for (const window of windows) {
    const folder = join(root, window);
    const vite = createRequire(join(folder, "package.json")).resolve("vite");
    const { build } = await import(pathToFileURL(vite).href);
    await build({
      root: folder,
      configFile: join(folder, "vite.config.ts"),
      logLevel: "error",
      build: { write: false },
      css: { postcss: { plugins: [collectStyles] } },
      plugins: [collect(folder)],
    });
  }
  const found = new Map();
  for (const file of files) {
    const path = file.replace(/^\0/, "").split("?")[0];
    if (!path.includes("node_modules")) continue;
    const { folder, name, version, license, repository, homepage } = packageOf(path);
    if (found.has(`${name}@${version}`)) continue;
    found.set(`${name}@${version}`, {
      name,
      version,
      license,
      url: address(repository) ?? homepage ?? `https://www.npmjs.com/package/${name}`,
      source: `https://www.npmjs.com/package/${name}/v/${version}`,
      features: new Set(),
      texts: textsIn(folder),
    });
  }
  return [...found.values()].sort(byName);
}
