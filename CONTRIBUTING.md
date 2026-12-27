# Contributing

Thank you for looking at Mirno. Start with [`docs/spec/README.md`](docs/spec/README.md) for what it should do and [`PROGRESS.md`](PROGRESS.md) for what works today.

Everyone who takes part keeps to the [code of conduct](CODE_OF_CONDUCT.md).

## Where to start

- **Something does not work:** open an issue. **Settings → Help** has a report you can read and paste.
- **You have an idea:** open an issue before you write much code, so nobody works for nothing. [`docs/decisions.md`](docs/decisions.md) says what was decided and why.
- **You want to help:** look for the label `good first issue`, or pick a line from the [known limits](docs/capabilities.md#known-limits).
- **You found a security hole:** report it [in private](SECURITY.md), not in an issue.

Fork the repository, make a branch, and open a pull request to `main`. Keep it to one subject, and say how you checked it.

## Set up

You need `rustup`, which installs the Rust of `rust-toolchain.toml`, Node 22 or later and pnpm 11. Linux also needs the [Tauri system packages](https://v2.tauri.app/start/prerequisites/).

```bash
pnpm install
```

```bash
pnpm dev:web
```

`pnpm dev:web` runs the real service against synthetic databases in a normal browser. It keeps its data in `.mirno/`, and `--fresh` starts over. `pnpm dev:desktop` opens the native window.

The component tests need a Chromium. Install one with the command below, or set `MIRNO_CHROMIUM` to one you have.

```bash
pnpm --filter @mirno/desktop exec playwright install chromium
```

## Before you open a pull request

```bash
pnpm verify
```

It runs the first four groups of this table and prints the output of what failed. `pnpm verify web` runs one group.

| Group       | Command                                | Covers                                                                                                                                         |
| ----------- | -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `web`       | `pnpm format:check`                    | Formatting                                                                                                                                     |
|             | `pnpm check`                           | Types, and that the bundled view matches its source                                                                                            |
|             | `pnpm test`                            | The views, the view for other programs, the window and the website, in a browser                                                               |
|             | `pnpm build:web`                       | The window as it ships, without the development bridge                                                                                         |
|             | `pnpm build:site`                      | The website. See [its README](apps/site/README.md)                                                                                             |
| `licenses`  | `pnpm licenses:check`                  | That every licence that ships is accepted, and the notices are current                                                                         |
|             | `pnpm test:release`                    | That the version is the same everywhere and is in the changelog                                                                                |
|             | `pnpm test:licenses`                   | The rules of that check                                                                                                                        |
| `rust`      | `pnpm contracts:check`                 | That the generated contracts match `crates/contracts`                                                                                          |
|             | `pnpm lint:rust`                       | Clippy, without warnings                                                                                                                       |
|             | `pnpm test:rust`                       | The Rust tests                                                                                                                                 |
| `tools`     | `pnpm test:mcp`                        | The protocol of `mirno-mcp`                                                                                                                    |
|             | `pnpm test:agents`                     | Whole answers with stand-ins for both agents, and paired programs                                                                              |
|             | `pnpm test:parity`                     | That the in-memory service of the component tests answers like the real one                                                                    |
| `servers`   | `pnpm test:servers`                    | PostgreSQL and MySQL in disposable containers. Needs Docker                                                                                    |
| `installed` | `pnpm test:agents:codex`               | The Codex installed here, with a script as its model. No account                                                                               |
|             | `pnpm test:agents:views`               | Views through the installed Claude Code and Codex, with a script as the model                                                                  |
| by hand     | `pnpm --filter @mirno/mcp-view render` | The view for other programs in Chromium, as pictures                                                                                           |
|             | `pnpm screenshots`                     | Nothing. Takes the pictures of the README and the website anew, after a change to how the window looks. `site` takes only those of the website |
|             | `pnpm measure`                         | Start, memory, first page, stopping and scrolling of a release build, on macOS                                                                 |
|             | `pnpm test:agents:live`                | A conversation with the real Claude Code. Uses your sign-in and counts to your usage                                                           |

Run `servers` after a change to a driver or to the SQL check (its SSH tests need OpenSSH's `sshd` and say so when it is missing), and `installed` after a change to agents, views or paired programs. After a change to `packages/views` or `packages/mcp-view`, run `pnpm --filter @mirno/mcp-view build`: `mirno-mcp` ships the built file.

After adding or updating a dependency that ships, run `pnpm licenses:generate`. [docs/licenses.md](docs/licenses.md) says what to do when it refuses one.

The checks run on your computer. The same ones can run on GitHub, but only a maintainer starts them there. [docs/releasing.md](docs/releasing.md) says how a version is released.

- Use synthetic fixtures and disposable databases only.
- Change contracts in `crates/contracts`, then run `pnpm contracts:generate`.
- A change to reading, permissions or recovery needs a test that shows the refusal, not only the success.
- If a rule cannot be enforced, leave the capability disabled and say why.

Contributions are made under the [MIT licence](LICENSE).
