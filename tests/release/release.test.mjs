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

it("sends security problems to the private page of this repository", () => {
  const page = `${product.repository.url}/security/advisories/new`;
  assert.ok(read(".github/ISSUE_TEMPLATE/config.yml").includes(page));
});
