# Progress

Updated 2026-12-24. What was decided on the way is in [`docs/decisions.md`](docs/decisions.md), and how to run the checks is in [`CONTRIBUTING.md`](CONTRIBUTING.md).

| Milestone              | State       |
| ---------------------- | ----------- |
| M0 · Risk checks       | Nearly done |
| M1 · Vertical slice    | Gate met    |
| M2 · Database parity   | Gate met    |
| M3 · Live integrations | In progress |
| M4 · Recovery          | Gate met    |
| M5 · Release candidate | In progress |

**Next incomplete criterion:** M3, a real answer from Codex, which needs an account with usage left. Every part of M4 is built and was looked at in the macOS app.

## Gates

**M0 · Risk checks**

| Criterion                          | Result                                                                                                                                                                                                         |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Native shell launches              | Yes, on macOS. Start, restart, quit, the pairing and access dialogs, the connection window, the removal dialog, the review window and the file dialogs were looked at on sample data. Not on Windows or Linux. |
| Large grid scrolls                 | Yes. One million generated rows, in a browser.                                                                                                                                                                 |
| T3 renders a result, or a fallback | Partly. The view works in a stand-in with the rules of T3 Code, and the fallback is a text. T3 Code itself was not opened. See [`docs/t3-code.md`](docs/t3-code.md).                                           |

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
| Choosing the agent's program by hand       | Built. Tested with a stand-in that lies where Mirno does not look. The system's file dialog was seen on macOS.                    |
| Reviewed summary when the provider changes | Built. Mirno drafts it, a person checks it, and only then it goes along.                                                          |

**M4 · Recovery.** "Local staged edits, typed plans, journal, conditional reverts and independent review. Concurrency, crash and authorization tests pass on each eligible engine." Met. Changes work on all three engines. How it works is in [`docs/changes.md`](docs/changes.md).

- Tests on real SQLite files, PostgreSQL 18 and MySQL 8.4 cover conflicts, one-time approval, expiry, rights, a refused journal, a lost answer, a stop at the commit and a restart. They are in `crates/core/tests` (`changes.rs`, `edits.rs`, `dump_tests.rs`), `crates/drivers/tests` and `crates/bridge/tests/setup_servers.rs`.
- By hand on sample data on 2026-12-23 and 2026-12-24, in a browser and in the macOS app: a change was proposed by an agent and by editing cells, reviewed, saved and reverted on each engine. An edit from outside stopped the revert. A change for Production was tested on its dump, and Production kept its rows.
- An audit of the code on 2026-12-24 found five faults and six places that were hard to maintain. All are fixed. What was decided is in [`docs/decisions.md`](docs/decisions.md). In the macOS app on the same day, an approval that was pressed after the question had run out changed nothing, and Mirno said why.
- Of the six fixes before that audit, the whole focus frames of the table were seen in the macOS app. Covered by tests but not seen there: a change whose connection was removed, a preview that expires in the main window, the name of a MySQL database in the system dialog, the focus in the project menu, and the words of the removal dialog.

| Part of M4                        | State                                                                                        |
| --------------------------------- | -------------------------------------------------------------------------------------------- |
| Review, approval and receipts     | Works on SQLite, PostgreSQL and MySQL                                                        |
| Revert and unknown outcomes       | Works on SQLite, PostgreSQL and MySQL                                                        |
| A person writes the change        | As an `UPDATE` in a tab, or by editing cells of a result. Both with Propose change.          |
| An account of its own for changes | Built for PostgreSQL and MySQL, with a script that makes it. The check says whether it fits. |
| Testing a change on a dump first  | Works on SQLite, PostgreSQL and MySQL                                                        |

**M5 · Release candidate.** "Platform packaging, accessibility, performance, documentation, license review. Matrix and known limitations published internally, no untested production write pathway enabled." In progress.

| Part of M5     | State                                                                                                                                                                                                                          |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Accessibility  | Every state of the windows is checked on four screens at each merge. Not tried with a screen reader. See [`docs/accessibility.md`](docs/accessibility.md).                                                                     |
| Performance    | Start, memory, scrolling, first page and stopping were measured on one Mac and meet the goals. The first start after switching the computer on is open. See [`docs/performance.md`](docs/performance.md).                      |
| Packaging      | Not started                                                                                                                                                                                                                    |
| Documentation  | Not started                                                                                                                                                                                                                    |
| License review | What ships was checked and nothing stands in the way of paid builds. The notices are in the app, and each merge checks them. The terms themselves wait for the owner and a lawyer. See [`docs/licenses.md`](docs/licenses.md). |

## Known gaps

- The classifier refuses some harmless PostgreSQL queries: when a column shares its name with a table or alias in the same statement, it is treated as reading the whole row.
- SQLite identity checks do not notice an in-place overwrite that keeps the same file and header.
- On Windows only the Rust tests have run, in an earlier CI run. Eight failed because of how the tests were written. They were changed, and that has not been confirmed on Windows. The app itself has not been started there.
- A view has not been looked at in T3 Code itself, and the window coming forward for a program has not been seen in the native app.
- The browser tests run in Chromium. The macOS app draws with WebKit, where layout can differ, and that is only looked at by hand.
- The native windows and dialogs were only seen on macOS. On Linux, Enter presses Allow because Allow has the default focus.
- SQLite's 512 MiB memory cap covers the whole process, including Mirno's own metadata file. One heavy query can take most of it, so other queries can fail while it runs. Audit records and result summaries wait for memory and try again; other metadata writes report the error. A cap per query needs a separate process.
- Provider terms have not been reviewed: Anthropic's for running Claude Code in a product and OpenAI's for Codex. Therefore an official build must wait for the owner and a lawyer.
- A qualified PostgreSQL column that shares a function's name, such as `orders.date`, and a SQLite column called `rank` both count as reading the whole row. This refuses a query only when the grant denies a column.
- Only PostgreSQL 18 and MySQL 8.4 were tested. The oldest versions Mirno accepts, PostgreSQL 14 and MySQL 8.0.16, were not. Neither was MySQL 8.0.19, the oldest that changes are offered on.
- The tests use a stand-in for the credential store. The macOS Keychain was only used by hand.
- Quit from the Dock and logging out end the app without asking about unsaved input.
- The checks run on one Mac. The Rust tests passed on Linux before pairing was added, and not since.
