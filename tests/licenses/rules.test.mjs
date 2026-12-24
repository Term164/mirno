import assert from "node:assert/strict";
import { test } from "node:test";
import { problemsOf } from "../../scripts/lib/license-rules.mjs";
import { notices } from "../../scripts/lib/notices.mjs";

const rules = {
  accepted: { MIT: "", "Apache-2.0": "", "MPL-2.0": "" },
  sourceOffered: ["MPL-2.0"],
  refusedFeatures: { native: { feature: "vendored", why: "It compiles in other code." } },
  clarified: {},
  missingTexts: {},
  compiledIn: [],
};
const item = (over = {}) => ({
  name: "part",
  version: "1.0.0",
  license: "MIT",
  url: "https://example.test/part",
  source: "https://example.test/part/1.0.0",
  features: new Set(),
  texts: [{ name: "LICENSE", notice: false, text: "The text of part." }],
  ...over,
});
const problems = (crates, over = {}) =>
  problemsOf({ ...rules, ...over }, { crates, packages: [], toolchain: "1.0.0" });
const written = (crates, over = {}) =>
  notices({ ...rules, ...over }, { crates, packages: [], stored: (name) => `Stored ${name}.` });

test("a part under an accepted license, with its text, may ship", () => {
  assert.deepEqual(problems([item(), item({ name: "two", license: "GPL-3.0 OR MIT" })]), []);
});

test("a part under another license, or under none, may not", () => {
  assert.match(problems([item({ license: "GPL-3.0" })])[0], /GPL-3\.0, which is not accepted/);
  assert.match(problems([item({ license: "SEE LICENSE IN x" })])[0], /not a license expression/);
  assert.match(problems([item({ license: null })])[0], /names no license/);
});

test("a part without its license text may not ship, and a notice is no license text", () => {
  const texts = [{ name: "NOTICE", notice: true, text: "Made by us." }];
  assert.match(problems([item({ texts: [] })])[0], /without the text/);
  assert.match(problems([item({ texts })])[0], /without the text/);
  assert.deepEqual(problems([item({ texts })], { missingTexts: { part: "part.txt" } }), []);
});

test("a feature that compiles in code under another license is refused", () => {
  const native = (feature) => [item({ name: "native", features: new Set([feature]) })];
  assert.deepEqual(problems(native("default")), []);
  assert.match(problems(native("vendored"))[0], /compiles in other code/);
});

test("an exception that is no longer needed has to go", () => {
  assert.match(problems([item()], { missingTexts: { part: "x" } })[0], /"missingTexts" names part/);
  assert.match(problems([item()], { clarified: { gone: { license: "MIT" } } })[0], /names gone/);
});

test("code inside a part is read again when that part or the toolchain changes", () => {
  const inside = (follows) => ({
    compiledIn: [{ name: "Inner", version: "1.0.0", license: "MIT", url: "u", follows }],
  });
  assert.deepEqual(problems([item()], inside({ crate: "part", version: "1.0.0" })), []);
  assert.match(problems([item()], inside({ crate: "part", version: "0.9.0" }))[0], /no longer/);
  assert.deepEqual(problems([], inside({ toolchain: true })), []);
  const newer = problemsOf(
    { ...rules, ...inside({ toolchain: true }) },
    { crates: [], packages: [], toolchain: "1.1.0" },
  );
  assert.match(newer[0], /the toolchain is 1\.1\.0/);
});

test("values copied into a file of ours are read again when the file names another version", () => {
  const copied = {
    compiledIn: [
      { name: "Palette", version: "1.8.0", license: "MIT", url: "u", follows: { file: "a.ts" } },
    ],
  };
  const withFile = (text) =>
    problemsOf(
      { ...rules, ...copied },
      { crates: [], packages: [], toolchain: "1.0.0", source: () => text },
    );
  assert.deepEqual(withFile("The palette, version 1.8.0, copied."), []);
  assert.match(
    withFile("The palette, version 1.9.0, copied.")[0],
    /does not say "version 1\.8\.0"/,
  );
  assert.match(withFile(null)[0], /copied into a\.ts, which is gone/);
});

test("the notices name the source only where the license asks for it", () => {
  assert.match(written([item({ license: "MPL-2.0" })]), /Source code .+example\.test\/part\/1/);
  assert.doesNotMatch(written([item({ license: "MPL-2.0 OR MIT" })]), /Source code/);
});

test("of a choice with MIT its text is given, together with every notice", () => {
  const texts = [
    { name: "LICENSE-APACHE", notice: false, text: "Apache text." },
    { name: "LICENSE-MIT", notice: false, text: "MIT text." },
    { name: "NOTICE", notice: true, text: "Made by us." },
  ];
  const choice = written([item({ license: "MIT OR Apache-2.0", texts })]);
  assert.match(choice, /MIT text\./);
  assert.match(choice, /Made by us\./);
  assert.doesNotMatch(choice, /Apache text\./);
  const both = written([item({ license: "MIT AND Apache-2.0", texts })]);
  assert.match(both, /MIT text\./);
  assert.match(both, /Apache text\./);
});

test("the same text is written once for all the parts that have it", () => {
  const text = written([
    item(),
    item({ name: "two", texts: [{ name: "LICENSE", text: "The text\n of part." }] }),
  ]);
  assert.equal(text.match(/text\s+of part\./g).length, 1);
  assert.match(text, /part 1\.0\.0, two 1\.0\.0/);
});
