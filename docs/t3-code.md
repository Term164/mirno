# Views in T3 Code

An agent in T3 Code can show a result of Mirno below its tool call: a table, a bar chart or a line chart, with the SQL behind it and a button that opens the tab in Mirno. This page is about those views. How a program gets access is in [programs](programs.md).

**Not checked yet: a view inside T3 Code itself.** Everything here was tested with a stand-in that follows T3 Code's rules, and with the installed Claude Code and Codex. The rules were read from the source of T3 Code (commit ce9b6007). The installed 0.1.17 has them too.

## Set it up

Pair T3 Code as [programs](programs.md) describes, and add the entry in T3 Code under Settings, then Tools. New agent sessions get it.

To look at the views without a database, use the sample data instead:

```sh
cargo build --release -p mirno-mcp
```

```json
{
  "mcpServers": {
    "mirno": { "command": "/absolute/path/to/mirno-mcp", "args": ["--demo"] }
  }
}
```

Ask the agent to show `sample_signup_change`, `sample_weekly_signups` or `sample_accounts`. Without `--demo` and without a pairing, every tool answers `APP_NOT_RUNNING`.

## How the rows get there

T3 Code keeps the whole answer of a tool an agent called, and gives it to the view again later. An answer with rows in it would leave them in T3 Code's own database. So the agent's call never carries them:

1. The agent calls `show_result`. Mirno opens a tab and answers with a text. Beside the text, where no model reads, is a ticket.
2. T3 Code starts the view and hands it the answer.
3. The view calls `read_view` with the ticket and gets a page of rows. T3 Code passes this answer to the view alone. It does not keep it, and the agent does not hear of it.

A ticket is an opaque name for one version of one result. It opens nothing by itself:

- It counts only on the connection it was given on. Another program, or the same program after it connected again, gets `RESULT_EXPIRED`.
- Mirno checks the access again for every page. After a grant is taken back, a view that is drawn again shows no rows. Rows already on screen stay until then.
- It ends with the connection, with the result and when Mirno closes. The oldest one goes when a connection has `pairing.viewsPerSessionMax` of them.

The view says so when it cannot get the rows, for example because the agent has stopped. The result keeps its tab in Mirno.

## What a view can do

It can call two tools: `read_view`, and `open_workspace` for the button. T3 Code asks the person before the second one, because it does more than read. The button brings Mirno forward, on the project and the tab of the result. An agent can ask for the same. One program can do so only `pairing.openingsMax` times in `pairing.openingSeconds`. Nothing in a view can approve, change or run anything.

The view is one HTML file inside `mirno-mcp`. It loads nothing and connects to nothing. Text from a database is shown as text.

Charts follow the same rules as in Mirno's window, from `packages/views/src/plain.ts`. If the rows do not fit the chart the agent asked for, the view shows a table and the reason. A chart is drawn from all its rows. A table shows the first 50 and says how many there are.

## Programs without views

Every program is told about the view, because Claude Code does not say whether the app that runs it can show one. A program without views shows the text. It says that the result is in Mirno, and holds no rows.

`read_view` is marked as a tool for views. Claude Code and Codex do not offer it to the model. A program that ignores the mark would offer it, but the model would have no ticket to call it with, unless the program shows it that too. It would then get rows the person already allowed that program to have.

## Tests

| Command                                     | Covers                                                                                                                                                                                                                       |
| ------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `pnpm test:agents:views`                    | The installed Claude Code and Codex, each with an empty profile and a script as its model. No row, no ticket and no tool for views reaches the model, and the app around it gets the page. Run it after an update of either. |
| `pnpm --filter @mirno/mcp-view render`      | The built view in a real Chromium, inside the stand-in in `tests/mcp/host`. First with the sample data, then paired with the real service: two pages of rows, the button, and access taken back.                             |
| `pnpm --filter @mirno/mcp-view test`        | Reading answers, loading pages, text and the talk with the host.                                                                                                                                                             |
| `node --test tests/mcp/mcp.test.mjs`        | The protocol of `mirno-mcp`.                                                                                                                                                                                                 |
| `cargo test -p mirno-core --test clients`   | Who a ticket counts for, and when it ends.                                                                                                                                                                                   |
| `pnpm --filter @mirno/mcp-view check:fresh` | The committed `apps/mcp/assets/result.html` matches its source. `build` writes it.                                                                                                                                           |

`render` needs a Chromium. Set `MIRNO_CHROMIUM` to an installed one if Playwright has none.

Versions tested: Claude Code 2.1.357 and Codex 0.180.0, on macOS. T3 Code on another computer is out of scope.
