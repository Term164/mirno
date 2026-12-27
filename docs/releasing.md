# Releasing

How a version of Mirno gets its number, its tag and its page. No version has been released yet.

## Before the first one

- There are no installers. A first release can be source code only, and its page has to say so.
- Signed builds wait for the owner and a lawyer, see [the limits of agents](agents.md#limits) and [licences](licenses.md).
- The app looks for newer versions on the page of the newest release. Such a release must not be marked as a pre-release, because GitHub leaves those out.

## Each time

1. Choose the number. A fault that is fixed raises the last part. Something new raises the middle one.
2. Write it into `Cargo.toml` at the root, into `apps/desktop/src-tauri/tauri.conf.json` and into every `package.json` that has a version. Run `cargo check`, so that `Cargo.lock` follows. `pnpm test:release` fails when one was missed.
3. In [`CHANGELOG.md`](../CHANGELOG.md), describe what changed for the people who use Mirno, and replace "not released" with the day.
4. Run every check, also the ones that need Docker and the installed agents:

   ```sh
   pnpm verify web licenses rust tools servers installed
   ```

5. Merge it into `main` through a pull request.
6. Tag that commit. The name is `v` and the number, because the app reads it from there:

   ```sh
   git tag -a v0.1.0 -m "Mirno 0.1.0"
   ```

   ```sh
   git push origin v0.1.0
   ```

7. Make the page of the release from the part of the changelog:

   ```sh
   gh release create v0.1.0 --verify-tag --title "Mirno 0.1.0" --notes-file notes.md
   ```

A tag that is public is not moved. A mistake gets a new number.

## The website

It is published on its own, whenever its text or its pictures change. How is in [its README](../apps/site/README.md#publish-it).
