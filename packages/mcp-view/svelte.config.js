import path from "node:path";
import { fileURLToPath } from "node:url";
import { scopedClass } from "./scripts/scoped-class.mjs";

const repository = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

export default {
  compilerOptions: { cssHash: scopedClass(repository) },
};
