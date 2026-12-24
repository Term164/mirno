import assert from "node:assert/strict";
import { test } from "node:test";
import { allowed } from "../../scripts/lib/spdx.mjs";

const accepted = new Set(["MIT", "ISC", "Apache-2.0 WITH LLVM-exception"]);
const ok = (text) => allowed(text, (name) => accepted.has(name));

test("one license of a choice is enough", () => {
  assert.equal(ok("GPL-3.0 OR MIT"), true);
  assert.equal(ok("GPL-3.0/MIT"), true);
  assert.equal(ok("GPL-3.0 OR LGPL-2.1"), false);
});

test("every license of a combination is needed", () => {
  assert.equal(ok("MIT AND ISC"), true);
  assert.equal(ok("MIT AND GPL-3.0"), false);
  assert.equal(ok("MIT OR ISC AND GPL-3.0"), true);
  assert.equal(ok("(MIT OR ISC) AND GPL-3.0"), false);
});

test("an exception belongs to its license", () => {
  assert.equal(ok("Apache-2.0 WITH LLVM-exception"), true);
  assert.equal(ok("Apache-2.0"), false);
  assert.equal(ok("MIT WITH other-exception"), false);
});

test("text that is not an expression is refused, not passed", () => {
  for (const text of ["", "MIT ISC", "MIT OR", "(MIT", "MIT)", "SEE LICENSE IN file"])
    assert.throws(() => ok(text), /not a license expression/, text);
});
