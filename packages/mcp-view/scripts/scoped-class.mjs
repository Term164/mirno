import path from "node:path";

/**
 * Names the class that keeps a component's styles to itself after its path in the repository.
 *
 * Svelte's own name comes from the path below the folder the build is started in, and from the
 * whole path for a file outside it. The built file would differ from one checkout to the next.
 */
export const scopedClass =
  (repository) =>
  ({ filename, hash }) => {
    const inRepository = path.relative(repository, path.resolve(filename));
    return `svelte-${hash(inRepository.split(path.sep).join("/"))}`;
  };
