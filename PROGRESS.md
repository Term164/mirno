# Progress

Updated 2026-12-23.

| Milestone              | State       |
| ---------------------- | ----------- |
| M0 · Risk checks       | Nearly done |
| M1 · Vertical slice    | Gate met    |
| M2 · Database parity   | Gate met    |
| M3 · Live integrations | In progress |
| M4 · Recovery          | Not started |
| M5 · Release candidate | Not started |

**Next incomplete criterion:** M3, a real answer from Codex. It needs an account with usage left.

## Gates

**M0 · Risk checks**

| Criterion                          | Result                                                                                                                                                               |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Native shell launches              | Partly. On macOS the bundle builds, starts its service, creates its sample data and stops cleanly, according to its log. Nobody has looked at the window yet.        |
| Large grid scrolls                 | Yes. One million generated rows, in a browser.                                                                                                                       |
| T3 renders a result, or a fallback | Partly. The view works in a stand-in with the rules of T3 Code, and the fallback is a text. T3 Code itself was not opened. See [`docs/t3-code.md`](docs/t3-code.md). |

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

**M3 · Live integrations.** "Real opt-in sessions run authorized reads. Revoking a grant stops future fetches. Manual IDE remains usable offline." Met with Claude Code 2.1.356 on 2026-12-23, on sample data. For Codex everything up to its service works. A real answer is open.

- `pnpm test:agents:live` asks the real Claude Code three questions. It asked for access and read, answered a follow-up from the conversation, and was refused once its grants were revoked.
- By hand with `pnpm dev:web --live-agents`: it drew a weekly chart, and it ignored and reported the instruction planted in a table comment.
- A program that Mirno did not start was paired and read after a yes: once with the real Claude Code as the other program, and in `pnpm test:agents` with a small stand-in. How it works is in [`docs/programs.md`](docs/programs.md).
- `pnpm test:agents:codex` runs whole answers through the installed Codex with a script on this computer as its model. Codex kept to Mirno's tools, although its profile held a trusted hook, a tool server, a notifier and instructions.
- `pnpm test:agents:views` shows a result as a view through the installed Claude Code and Codex. The view got the rows. The model got a text without rows. How it works is in [`docs/t3-code.md`](docs/t3-code.md).
- Without an agent, tabs, queries and connections work as before.

| Part of M3                                 | State                                                                                                                             |
| ------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------- |
| Claude Code                                | Works on macOS. Unavailable on Windows, with a reason. Not run on Linux.                                                          |
| Conversation history                       | Done. A provider is only reminded of its own answers.                                                                             |
| Codex                                      | Built. The real 0.180.0 was tested with a script as its model. No real answer yet: no usage left.                                 |
| Pairing with programs Mirno did not start  | Done on macOS and Linux. Unavailable on Windows, with a reason. Not tried from T3 Code itself.                                    |
| Views in T3 Code                           | Built, with real connections. Tested in a stand-in and with the installed Claude Code and Codex. Not looked at in T3 Code itself. |
| Choosing the agent's program by hand       | Built. Tested with a stand-in that lies where Mirno does not look. The system's file dialog has not been seen on screen.          |
| Reviewed summary when the provider changes | Built. Mirno drafts it, a person checks it, and only then it goes along.                                                          |

**Review.** GPT-6.3-Astra and Claude Fable reviewed M1 and M2 separately, and Fable reviewed the fixes. Every finding was reproduced or traced in the code before it was fixed or set aside. For M3 a separate review of the link to agents found four important defects, among them a key that another program could have used first. All are fixed, each with a test. A separate review of pairing found no way to data that was not allowed, and a program that could ask again without end after a no. That and most smaller findings are fixed. The rest are listed as limits in [`docs/programs.md`](docs/programs.md). A separate review of Codex found no way around its isolation, and that the tests with stand-ins also looked at the person's own agents. That and the smaller findings are fixed. A separate review of the summary found no way for an answer to reach another agent. It found that the window did not say a query can hold values, which is fixed. What was decided on the way is in [`docs/decisions.md`](docs/decisions.md). A separate review of the views found no way to rows that were not allowed. It found that a program could bring the window forward without end, and that a result without rows was shown as an error. Both are fixed, each with a test. A separate review of picking a program found that a question sent at the moment of the change could reach a program before it was checked. The start now refuses it, with a test.

**Upkeep.** After M2 the whole code was audited for complexity, mixed concerns and repeated knowledge, and every item was fixed: the drivers, the service, the contracts, the MCP server and the window are split by what they own. Two fresh reviews, one of the Rust side and one of the window, compared old and new behaviour. No Rust test was dropped. The window review also found defects that were older than the split. They are fixed and have tests.

## Checks

Run on macOS on 2026-12-23. All passed.

| Command                                     | Covers                                                                                                                                    |
| ------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `pnpm format:check`                         | Formatting                                                                                                                                |
| `pnpm check`                                | Types                                                                                                                                     |
| `pnpm test`                                 | 550 tests of views, MCP view and desktop                                                                                                  |
| `pnpm lint:rust`                            | Clippy, no warnings                                                                                                                       |
| `pnpm test:rust`                            | 932 Rust tests                                                                                                                            |
| `pnpm test:servers`                         | 150 tests on PostgreSQL 18 and MySQL 8.4                                                                                                  |
| `pnpm test:parity`                          | 83 comparisons of the real service with the in-memory one                                                                                 |
| `node --test tests/mcp/mcp.test.mjs`        | 31 MCP protocol tests                                                                                                                     |
| `pnpm test:agents`                          | 18 tests of whole answers, with scripted stand-ins for both agents, of a switch between them, of a picked program, and of paired programs |
| `pnpm test:agents:codex`                    | 8 tests with the installed Codex and a script as its model. No account                                                                    |
| `pnpm test:agents:views`                    | 2 tests with the installed Claude Code and Codex as paired programs with views. No account                                                |
| `pnpm --filter @mirno/mcp-view render`      | The view in Chromium, with sample data and with the real service                                                                          |
| `pnpm test:agents:live`                     | One conversation with the real Claude Code. Uses the person's usage                                                                       |
| `pnpm --filter @mirno/mcp-view check:fresh` | The bundled MCP view matches its source                                                                                                   |
| `pnpm build:desktop`                        | The macOS app bundle                                                                                                                      |

`pnpm test` needs a Chromium. Run `pnpm --filter @mirno/desktop exec playwright install chromium`, or set `MIRNO_CHROMIUM` to one that is already installed.

## Known gaps

- The classifier refuses some harmless PostgreSQL queries: when a column shares its name with a table or alias in the same statement, it is treated as reading the whole row.
- SQLite identity checks do not notice an in-place overwrite that keeps the same file and header.
- On Windows only the Rust tests have run, in an earlier CI run. Eight failed because of how the tests were written. They were changed, and that has not been confirmed on Windows. The app itself has not been started there.
- The native app was last started before it used the Keychain and before its start-up was split. Since then the bundle has only been built.
- A view has not been looked at in T3 Code itself, and the window coming forward for a program has not been seen in the native app.
- The native window and access dialog have not been seen on screen on any platform. The dialog's text and consent rule are unit-tested. On Linux, Enter presses Allow because Allow has the default focus.
- SQLite's 512 MiB memory cap covers the whole process, including Mirno's own metadata file. One heavy query can take most of it, so other queries can fail while it runs. Audit records and result summaries wait for memory and try again; other metadata writes report the error. A cap per query needs a separate process.
- Provider terms have not been reviewed: Anthropic's for running Claude Code in a product and OpenAI's for Codex. Therefore an official build must wait for the owner and a lawyer.
- A qualified PostgreSQL column that shares a function's name, such as `orders.date`, and a SQLite column called `rank` both count as reading the whole row. This refuses a query only when the grant denies a column.
- Only PostgreSQL 18 and MySQL 8.4 were tested. The oldest versions Mirno accepts, PostgreSQL 14 and MySQL 8.0.16, were not.
- The macOS Keychain has not been used in a test. The tests use a stand-in for the credential store.
- Quit from the Dock and logging out end the app without asking about unsaved input.
- The checks above are from one Mac. CI starts by hand only, because a private repository pays for every minute. The Rust tests passed on Linux before pairing was added, and not since.
