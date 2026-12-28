// What a release needs to agree on, long before there is one. See docs/releasing.md.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { it } from "node:test";
import { root } from "../../scripts/lib/project.mjs";

const read = (path) => readFileSync(join(root, path), "utf8");
const json = (path) => JSON.parse(read(path));
const { product } = json("config/defaults.json");
const version = /^\[workspace\.package\][^[]*?^version = "([^"]+)"/ms.exec(read("Cargo.toml"))?.[1];

it("has one version everywhere", () => {
  const listed = execFileSync("git", ["ls-files", "package.json", "**/package.json"], {
    cwd: root,
  });
  const packages = listed.toString().trim().split("\n");
  const written = [...packages, "apps/desktop/src-tauri/tauri.conf.json"]
    .map((path) => [path, json(path).version])
    .filter(([, its]) => its !== undefined);
  assert.ok(written.length > 1);
  assert.deepEqual(
    written.filter(([, its]) => its !== version),
    [],
    `Cargo.toml says ${version}`,
  );
});

it("says in the changelog what is in this version", () => {
  assert.match(read("CHANGELOG.md"), new RegExp(`^## ${version.replaceAll(".", "\\.")} · `, "m"));
});

it("publishes the website at the address it names for itself", () => {
  const { routes, assets, workers_dev, preview_urls } = json("apps/site/wrangler.json");
  const { hostname } = new URL(json("config/site.json").address);
  assert.deepEqual(routes, [
    { pattern: hostname, custom_domain: true },
    { pattern: `www.${hostname}`, custom_domain: true },
  ]);
  assert.equal(assets.not_found_handling, "404-page");
  assert.deepEqual([workers_dev, preview_urls], [false, false], "it has no second address");
});

it("lets no browser keep the answer that a file of the website is missing", () => {
  // Cloudflare gives a missing file the headers of its address. While a new version is rolled out,
  // some of its files are missing for a moment.
  assert.doesNotMatch(read("apps/site/public/_headers"), /cache-control/i);
});

it("sends security problems to the private page of this repository", () => {
  const page = `${product.repository.url}/security/advisories/new`;
  assert.ok(read(".github/ISSUE_TEMPLATE/config.yml").includes(page));
});

it("installs under a name of its own, so a build for development keeps its data apart", () => {
  const { identifier, bundle } = json("apps/desktop/src-tauri/tauri.bundle.conf.json");
  const domain = new URL(json("config/site.json").address).hostname.split(".").reverse().join(".");
  assert.equal(identifier, `${domain}.desktop`);
  assert.notEqual(identifier, product.developmentIdentifier);
  for (const kind of ["dmg", "nsis"])
    assert.ok(bundle.targets.includes(kind), `${kind} is something to download`);
});

it("leaves the sample projects and the simulated agent out of what people install", () => {
  assert.equal(json("package.json").scripts["build:release"], "node scripts/build-release.mjs");
  assert.match(read("scripts/build-release.mjs"), /"--", "--no-default-features"/);
});

it("says the same about a download on the site and in the README", () => {
  const { released } = json("config/site.json");
  const none = read("README.md").includes("There are no downloads yet");
  assert.equal(none, released === null, `config/site.json says ${released}`);
});
