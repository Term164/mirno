# Mirno in T3 Code

Mirno ships a stdio MCP server, `mirno-mcp`, that an agent host can start. To use real connections from T3 Code or another host, [pair it](programs.md). This page is about the sample data and the inline view, which is a spike. It proves two things: a host can register the server, and a host that supports MCP Apps can show a Mirno result inline.

Status of the live check: **the render inside T3 Code itself is not verified.** T3 Code 0.1.17 is installed on the development machine, but it was not opened for this work. What was tested is described under "What was tested".

## What the server does

| Mode               | Behaviour                                                                                                                            |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| Default            | Every tool answers with an error result, code `APP_NOT_RUNNING`. Without a key the server cannot reach the app.                      |
| `--demo`           | Serves synthetic data from a fictional project called Lumen. Every result is labelled "Sample data". It never reads a real database. |
| `--pairing <file>` | The tools of the running app, for a program that was [paired](programs.md). Text only.                                               |

Tools of these two modes (two, fixed): `list_targets` and `show_result`. There is no tool to approve, commit, read credentials or grant access, and a test checks the list.

`show_result` takes a `resultId` and an optional `view` (`table` or `chart`). In demo mode the handles are `sample_signup_change`, `sample_weekly_signups` and `sample_accounts`.

## Build

```sh
cargo build --release -p mirno-mcp
```

The binary is `target/release/mirno-mcp`. It needs no Node: the view is a single HTML file, `apps/mcp/assets/result.html`, committed to the repository and embedded in the binary.

That file is generated from `packages/mcp-view`. After changing the view, run:

```sh
pnpm --filter @mirno/mcp-view build        # regenerates apps/mcp/assets/result.html
pnpm --filter @mirno/mcp-view check:fresh  # fails when the committed file is out of date (use in CI)
```

## Register it

Use the absolute path of the binary. Do not put secrets in the entry. The server needs none.

In T3 Code, open Settings, then Tools, and add an MCP server:

- Command: the absolute path to `mirno-mcp`
- Arguments: `--demo` to try the sample data, or none
- Environment: none required. `MIRNO_LOG` (for example `debug`) changes the log level. Logs go to standard error only.

Or edit `~/.t3/userdata/settings.json` by hand and add an entry under `mcpServers`. Replace the placeholder path with the real one for your machine:

```json
{
  "mcpServers": {
    "mirno": {
      "command": "/absolute/path/to/mirno-mcp",
      "args": ["--demo"]
    }
  }
}
```

Check the exact key names against the T3 Code version you run. The settings schema is the host's, not Mirno's, and it can change between releases.

## What the person sees

- **Host supports MCP Apps.** `show_result` opens a Mirno view inline: the target line ("Production · Read only" with a lock), the title, a compact table or chart, the SQL behind it, and a note about the dates. It follows the host's light or dark theme and works down to 320 px wide. The grid scrolls sideways inside its own frame. A table is always available next to a chart.
- **Host does not support MCP Apps.** The server sees that the host did not offer the UI extension. It sends text only: the target, the title, the row and column counts and the column names. It says that the values are in the Mirno app. It does not send rows, and it hides the `ui://` resource.

`content` never contains row values. Rows travel in the result's `_meta`, and the display details travel in `structuredContent`. A host can pass on both. Claude Code gives the model `structuredContent` instead of `content` when there is one, so neither may hold anything a model must not see once real data is served. An agent that Mirno starts gets `content` only. Database text is shown as inert text in the view and is never run as markup.

## What was tested

- `node --test tests/mcp` starts the real binary and speaks JSON-RPC to it: 31 tests. They cover the handshake with and without the UI extension, older protocol versions, tool and resource listing, exact tool names, `APP_NOT_RUNNING`, demo results, rows kept out of model-visible fields (including injection and markup strings), malformed input, unknown tools, resources and methods, garbage on the wire, clean exit, and that standard output carries only JSON-RPC.
- `cargo test -p mirno-mcp` covers the same rules at unit level.
- `pnpm --filter @mirno/mcp-view test` covers the view's parsing, the chart model, text escaping and the host handshake against a fake window.
- `pnpm --filter @mirno/mcp-view render` loads the built view in a real Chromium through a minimal host page (`tests/mcp/host/host.html`) under the default CSP the spec requires when no domains are declared. It takes 20 screenshots (five results, 320 px and 720 px, light and dark), and checks that the page does not scroll sideways, that the grid scrolls inside its frame, that markup and instruction text stay text, theme changes, ping, teardown, cancellation and standalone loading, and that the browser console stays clean. Set `MIRNO_CHROMIUM` to an installed Chromium if Playwright's own download is missing. Nothing is downloaded by the repository.

## Not verified

- The render inside T3 Code. The host page in `tests/mcp/host` follows the 2026-01-26 spec, but T3 Code may differ: sandbox attributes, theme variables, size handling or whether it supports MCP Apps at all.
- Any other host (Claude Desktop, VS Code, others).
- The T3 Code settings key names above, which come from reading its documentation and not from running it.

When you try it in T3 Code, start with `--demo`, ask the agent to "show sample_signup_change", and look for the inline view. If only text appears, the host does not offer the UI extension, and the text fallback is working as designed.
