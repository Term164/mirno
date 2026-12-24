import path from "node:path";
import { compile } from "svelte/compiler";
import { expect, test } from "vitest";
import { scopedClass } from "../scripts/scoped-class.mjs";

/** The class that Svelte gives to a component of the repository in the folder `repository`. */
function classOf(component, repository, options = {}) {
  const { css } = compile("<p>Text</p><style>p { color: red; }</style>", {
    filename: path.join(repository, component),
    cssHash: scopedClass(repository),
    ...options,
  });
  return /\.(svelte-[a-z0-9]+)/.exec(css.code)[1];
}

test("a component has the same class wherever the repository is", () => {
  const component = "packages/views/src/components/TargetIcon.svelte";
  const here = classOf(component, path.resolve("/one/mirno"));
  expect(classOf(component, path.resolve("/two/worktrees/mirno"))).toBe(here);
  expect(classOf("packages/views/src/components/Mark.svelte", path.resolve("/one/mirno"))).not.toBe(
    here,
  );
});

test("a component has the same class wherever the build is started", () => {
  // Svelte shortens a name below the folder the build is started in, and leaves others whole.
  const repository = path.resolve(import.meta.dirname, "../../..");
  const component = "packages/mcp-view/src/App.svelte";
  expect(classOf(component, repository)).toBe(
    classOf(component, repository, { rootDir: path.resolve("/elsewhere") }),
  );
});
