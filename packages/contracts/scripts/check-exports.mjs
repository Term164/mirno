// Fails when `src/index.ts` and `src/generated` disagree: a generated type that is not exported,
// an export of a file that is gone, or an export whose name differs from its file.
//
//   node scripts/check-exports.mjs

import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const src = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../src");
const generated = new Set(
  readdirSync(path.join(src, "generated"))
    .filter((file) => file.endsWith(".ts"))
    .map((file) => file.slice(0, -".ts".length)),
);

const exported = new Map();
const pattern = /^export type \{\s*([^}]+?)\s*\} from "\.\/generated\/([^"]+)";$/gm;
for (const [, names, file] of readFileSync(path.join(src, "index.ts"), "utf8").matchAll(pattern)) {
  exported.set(
    file,
    names.split(",").map((name) => name.trim()),
  );
}

const problems = [];
for (const file of [...generated].sort()) {
  if (!exported.has(file)) problems.push(`generated/${file}.ts is not exported from index.ts`);
}
for (const [file, names] of exported) {
  if (!generated.has(file))
    problems.push(`index.ts exports generated/${file}, which does not exist`);
  else if (names.length !== 1 || names[0] !== file)
    problems.push(
      `index.ts exports ${names.join(", ")} from generated/${file}.ts, expected ${file}`,
    );
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log(`All ${generated.size} generated types are exported from index.ts.`);
