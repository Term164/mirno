# Progress

Updated 2026-12-22.

| Milestone              | State       |
| ---------------------- | ----------- |
| M0 · Risk checks       | Nearly done |
| M1 · Vertical slice    | Gate met    |
| M2 · Database parity   | Gate met    |
| M3 · Live integrations | Not started |
| M4 · Recovery          | Not started |
| M5 · Release candidate | Not started |

**Next incomplete criterion:** M3, the first live integration with Codex. No provider has been contacted yet.

## Gates

**M0 · Risk checks**

| Criterion                          | Result                                                                                                                                                            |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Native shell launches              | Partly. On macOS the bundle builds, starts its service, creates its sample data and stops cleanly, according to its log. Nobody has looked at the window yet.     |
| Large grid scrolls                 | Yes. One million generated rows, in a browser.                                                                                                                    |
| T3 renders a result, or a fallback | The fallback is documented in [`docs/t3-code.md`](docs/t3-code.md). The view was rendered in Chromium through a minimal host page. T3 Code itself was not opened. |

**M1 · Vertical slice.** Checked by hand on 2026-12-22 with `pnpm dev:web`, which runs the real service against sample data:

- Asked the demo question on Production, allowed one access request and got the weekly chart with its SQL.
- Stopped a slow query with Esc. The tab reported it as cancelled.
- Started a slow query on Production and moved new tabs to Sandbox while it ran. The result came back to the Production tab only, and the next tab opened on Sandbox.

`pnpm dev:web` allows access requests by itself. In the desktop app a system dialog asks the person.

**M2 · Database parity.** "Same reporting scenario and negative tests pass on all three engines. No agent writer exists." Met on 2026-12-22, against SQLite, PostgreSQL 18 and MySQL 8.4 in disposable containers (`pnpm servers up`):

- One scenario runs on each engine through the real service: the weekly chart, exact values, definitions and plans, cancelling, and the refusals.
- The server tests replay hostile statements with the SQL check switched off, so the engine rules are tested on their own. How they work is in [`docs/server-engines.md`](docs/server-engines.md).
- Connections are added, checked and edited in their own window. Checked by hand in a browser with PostgreSQL and MySQL: a missing certificate authority, a wrong password and a good login each gave the right answer, and the new connection ran a query.
- What people and agents write is encrypted in Mirno's own file. An older plain-text file is converted at the next start.

**Review.** GPT-6.3-Astra and Claude Fable reviewed M1 and M2 separately, and Fable reviewed the fixes. Every finding was reproduced or traced in the code before it was fixed or set aside. What was decided on the way is in [`docs/decisions.md`](docs/decisions.md).

**Upkeep.** After M2 the whole code was audited for complexity, mixed concerns and repeated knowledge, and every item was fixed: the drivers, the service, the contracts, the MCP server and the window are split by what they own. Two fresh reviews, one of the Rust side and one of the window, compared old and new behaviour. No Rust test was dropped. The window review also found defects that were older than the split. They are fixed and have tests.

## Checks

Run on macOS on 2026-12-22. All passed.

| Command                                     | Covers                                                    |
| ------------------------------------------- | --------------------------------------------------------- |
| `pnpm format:check`                         | Formatting                                                |
| `pnpm check`                                | Types                                                     |
| `pnpm test`                                 | 518 tests of views, MCP view and desktop                  |
| `pnpm lint:rust`                            | Clippy, no warnings                                       |
| `pnpm test:rust`                            | 806 Rust tests                                            |
| `pnpm test:servers`                         | 150 tests on PostgreSQL 18 and MySQL 8.4                  |
| `pnpm test:parity`                          | 70 comparisons of the real service with the in-memory one |
| `node --test tests/mcp/mcp.test.mjs`        | 31 MCP protocol tests                                     |
| `pnpm --filter @mirno/mcp-view check:fresh` | The bundled MCP view matches its source                   |
| `pnpm build:desktop`                        | The macOS app bundle                                      |

`pnpm test` needs a Chromium. Run `pnpm --filter @mirno/desktop exec playwright install chromium`, or set `MIRNO_CHROMIUM` to one that is already installed.

## Known gaps

- The classifier refuses some harmless PostgreSQL queries: when a column shares its name with a table or alias in the same statement, it is treated as reading the whole row.
- SQLite identity checks do not notice an in-place overwrite that keeps the same file and header.
- Windows code paths have not been run on Windows.
- The native app was last started before it used the Keychain and before its start-up was split. Since then the bundle has only been built.
- The native window and access dialog have not been seen on screen on any platform. The dialog's text and consent rule are unit-tested. On Linux, Enter presses Allow because Allow has the default focus.
- An external client is not tied to a project yet. Without a grant it can list the names, environments and database types of every connection, and draft a proposal against any of them. It cannot read data. No external client can connect until pairing arrives in M3, and pairing must bind it to a project.
- SQLite's 512 MiB memory cap covers the whole process, including Mirno's own metadata file. One heavy query can take most of it, so other queries can fail while it runs. Audit records and result summaries wait for memory and try again; other metadata writes report the error. A cap per query needs a separate process.
- A qualified PostgreSQL column that shares a function's name, such as `orders.date`, and a SQLite column called `rank` both count as reading the whole row. This refuses a query only when the grant denies a column.
- Only PostgreSQL 18 and MySQL 8.4 were tested. The oldest versions Mirno accepts, PostgreSQL 14 and MySQL 8.0.16, were not.
- The macOS Keychain has not been used in a test. The tests use a stand-in for the credential store.
- Quit from the Dock and logging out end the app without asking about unsaved input.
- CI has not run: the GitHub account has a billing problem that only its owner can solve. Every result here is from one Mac.
