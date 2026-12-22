# Progress

Updated 2026-12-22.

| Milestone              | State       |
| ---------------------- | ----------- |
| M0 · Risk checks       | Nearly done |
| M1 · Vertical slice    | Gate met    |
| M2 · Database parity   | Not started |
| M3 · Live integrations | Not started |
| M4 · Recovery          | Not started |
| M5 · Release candidate | Not started |

**Add a connection (service side):** done, on `worktree-agent-a76f8d44cf8b98c13`. Setup contract, check report, access script, credential store, persistence and the dev-bridge surface exist. The setup window itself, the SSH host key probe, and the PostgreSQL and MySQL drivers are still open.

**Next incomplete criterion:** M2, "Same reporting scenario and negative tests pass on all three engines." Only SQLite has a driver today.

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

## Checks

Run on macOS on 2026-12-22. All passed.

| Command                                     | Covers                                  |
| ------------------------------------------- | --------------------------------------- |
| `pnpm format:check`                         | Formatting                              |
| `pnpm check`                                | Types                                   |
| `pnpm test`                                 | Views, MCP view and desktop components  |
| `pnpm lint:rust`                            | Clippy, no warnings                     |
| `pnpm test:rust`                            | 446 Rust tests                          |
| `node --test tests/mcp/mcp.test.mjs`        | 31 MCP protocol tests                   |
| `pnpm --filter @mirno/mcp-view check:fresh` | The bundled MCP view matches its source |
| `pnpm build:desktop`                        | The macOS app bundle                    |

`pnpm test` needs a Chromium. Run `pnpm --filter @mirno/desktop exec playwright install chromium`, or set `MIRNO_CHROMIUM` to one that is already installed.

## Known gaps

- PostgreSQL and MySQL stay unavailable until M2. Their sessions must pin `standard_conforming_strings = on` and a known `sql_mode`, and refuse a system schema as the default database, because the classifier assumes all three.
- The classifier refuses some harmless PostgreSQL queries: when a column shares its name with a table or alias in the same statement, it is treated as reading the whole row.
- SQLite identity checks do not notice an in-place overwrite that keeps the same file and header.
- Windows code paths have not been run on Windows.
- The native window and access dialog have not been seen on screen on any platform. The dialog's text and consent rule are unit-tested. On Linux, Enter presses Allow because Allow has the default focus.
- An external client is not tied to a project yet. Without a grant it can list the names, environments and database types of every connection, and draft a proposal against any of them. It cannot read data. No external client can connect until pairing arrives in M3, and pairing must bind it to a project.
- SQLite's 512 MiB memory cap covers the whole process, including Mirno's own metadata file. One heavy query can take most of it, so other queries can fail while it runs. Audit records and result summaries wait for memory and try again; other metadata writes report the error. A cap per query needs a separate process.
- On PostgreSQL the SQL check refuses `lpad`, `rpad`, `format` and `printf`, because one call can build a gigabyte. M2 should allow them within a limit, since people use them in ordinary reports.
- A qualified PostgreSQL column that shares a function's name, such as `orders.date`, and a SQLite column called `rank` both count as reading the whole row. This refuses a query only when the grant denies a column.
