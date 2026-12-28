# Agents on this computer

Mirno can answer with an agent a person has installed and signed in to. It starts their unmodified program, gives it Mirno's tools and nothing else, and leaves the sign-in to it. Mirno never reads a token.

Claude Code and Codex can answer. Programs that Mirno does not start are [paired](programs.md) instead.

## Which program

Mirno looks for each agent in the search path and in the folders under `agents.searchFolders`. A person can pick another program in Settings → Providers.

- The path comes from the file dialog of the system. The window only names the agent, so nothing that runs in the window can point Mirno at a program.
- A picked program is checked like one that was found: it has to tell its version and its sign-in. Until then no question goes to it.
- It stays picked until the person picks another one or lets Mirno look again, also when the check shows that it cannot answer. If it is gone, Mirno says so and starts no other one in its place.
- An answer that is being written keeps the program it began with. Access that was granted to the agent stays.
- The path is kept readable in Mirno's own file.

## One answer

A program runs for one answer, in an empty folder, with the environment variables that `agents` lists for it only. Mirno sends the question only to a session that has said it has Mirno's tools and nothing else, or lets no tool call pass until it has. Otherwise it stops the program.

Each tool call goes to the same tool host every other caller uses, so grants, limits and the SQL check apply. The agent gets text, never the data of a view.

A call that no grant covers puts a question to the person. It names the tables the call needs. On a connection marked Local it is asked once in a conversation instead, and covers reads of every table. `asks_once_per_conversation` in the environment rules decides that, and `request_access` is the only place that widens a question.

For each connection the person decides what agents may do there, when it is added and later under **Edit connection**:

| Choice                      | What happens                                                                                                                                                                                               |
| --------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Read without asking         | An agent in Mirno gets its grant without a question. Offered only for a connection marked Local. When the database is not on this computer, a system dialog confirms it once. A paired program still asks. |
| Ask me in each conversation | The question above. Every connection starts with this.                                                                                                                                                     |
| No access                   | No agent and no program sees the connection or can use it.                                                                                                                                                 |

Grants stay the one way to read. The choice only decides who answers the question, so hidden columns, the limits and the history work the same.

When the answer is done, stopped or has failed, its tool calls end first, and their queries with them. Then the program and everything it started is stopped. On macOS and Linux that is its process group, on Windows the job it runs in.

What was said before comes from Mirno's encrypted store, up to `limits.agentHistoryMaxChars`. A provider only gets back what it said itself, together with the questions and the SQL behind its answers. The programs are told to save nothing about the session.

### A question about something on screen

A button beside a statement, a table or a change sends that one thing with the question, in `about` of `sendPrompt`. The core writes what the agent is told, marked as data like everything else that comes from a database or a person's tab. The window says what goes along, and the person sends it by pressing the button. It gives no access. A question about the rows of one table sends the tab together with the name of the table.

The core refuses SQL that is too long, or that has the name of a restricted column in it or in a label or value of its parameters, a table the index does not have, and a change for another connection. The person sees the reason at the button, and nothing is stored.

### When another agent takes over

An agent does not see what another one answered. When there is something it missed, the pane says so and offers a summary.

1. Mirno writes the draft from its own store. It asks no agent, so it also works when the first one cannot answer any more.
2. The draft holds the questions and the queries. The answers are left out, because they can hold values from a database. A question, a query or a title can hold one too, so the person has to read it. A query also names tables and columns that the new agent may have no access to. A question that led only to a change proposal is not in the draft.
3. The person opens the draft, changes what they want and sends it with their next message. The window never sends a draft that was not opened. If more is answered in the meantime, what the person wrote stays, and the window says so.
4. The summary stays with that message, and that agent is reminded of it, up to `limits.agentSummaryMaxChars`. No other agent is.

A summary gives no access. The new agent asks for its own.

### Claude Code

1. Mirno makes a key for this answer and starts `claude` with it in the environment.
2. Claude Code starts `mirno-mcp`, which connects to a private socket and shows the key. The key opens one connection, and only for the program it was made for and what that started.
3. Claude Code lists its tools. Until they are exactly Mirno's, no tool call passes.
4. When the answer ends, the key ends first.

### Codex

1. Mirno starts `codex app-server` and asks for a session with `isolatedDynamicTools`. Codex then has only the tools Mirno names, and none of its own.
2. Codex has to confirm that the session is isolated, is not saved and has no instructions from elsewhere. Only then does it get the question.
3. Codex calls the tools over the pipe it speaks through. There is no socket and no key.
4. If Codex asks for anything else, such as leave to run a command, or reports a step that is not speech, thought or a call of a tool Mirno gave it, Mirno stops it.

### Models and thinking levels

Mirno has no list of its own. It asks each program for its models, their names and how hard each can think, when it checks the program. Claude Code answers this when a session begins and Codex in `model/list`. Neither needs a question, so it uses nothing of a plan. Of the answer of Claude Code, which also names the account, only the models are read.

The first model is the program's own choice. "Automatic" leaves the thinking level to the program. A model or a level that is not listed any more is refused before anything is sent. A program that gives no list can still be asked, and then answers with its own choice.

| Part                                      | Where                                    |
| ----------------------------------------- | ---------------------------------------- |
| Program, versions, folders, variables     | `agents` in `config/defaults.json`       |
| What the agent is told                    | `crates/agents/src/live/instructions.md` |
| Starting, stopping and checking a program | `crates/agents/src/live`                 |
| Socket and keys                           | `crates/link`                            |
| Tool names, descriptions and arguments    | `ToolCall` in `crates/contracts`         |

## Try it

```sh
pnpm dev:web --live-agents   # the app in a browser, on sample data
pnpm dev:web --live-agents --program-file /path/to/program   # what the file dialog answers; a browser has none
```

The tests are listed in [`CONTRIBUTING.md`](../CONTRIBUTING.md). `pnpm test:agents:codex` gives Codex a profile with instructions, a trusted hook, a tool server and a notifier in it. It first shows that all four work in a session that is not isolated. Then it shows that none reaches a session of Mirno, and that nothing of the conversation is in the profile afterwards. Run it after an update of Codex.

## Limits

- On Windows, Mirno starts `.exe` files only. An agent that was installed with npm is a batch file there and is not found. Use the installer of its maker, which Mirno shows.
- On Windows an agent is not told to stop. Its input ends, and after a moment it is ended.
- On a Mac, Mirno asks the file dialog for the link a person picks and not for the file behind it, so an update that moves the link is followed.
- Mirno does not check who made a picked program. It runs with the rights of the person, like one started from a terminal.
- Codex has not answered a real question in Mirno yet. That needs an account with usage left. Everything up to its service was tested with version 0.180.0.
- `isolatedDynamicTools` is part of what Codex calls its experimental interface. If a later version drops it, Mirno stops the session and says so.
- A service that Codex reaches with a key from the environment does not work, because Mirno passes on only the listed variables.
- Another program of the same user can read the environment of a running program, and the key of Claude Code with it. Mirno asks the system who is calling, so the key is of no use to that program. On Windows the system names the program that opened the connection, which can have passed it on. A program that can take over a process of the same user is outside what Mirno can defend against.
- A setting that an organisation manages on the computer still applies to Claude Code, hooks included. The settings and hooks of the person and of a project do not. This was checked with version 2.1.356 by planting hooks. When Codex runs a hook, Mirno stops it. Settings an organisation manages for Codex were not tested.
- An agent that hangs after it has started is not stopped by a time limit, because it may be waiting for a person. Stop ends it.
- When Mirno crashes, the agent loses its tools at once, but can take a few seconds to finish its sentence.
- No lawyer has read the providers' terms for this use: Anthropic's Commercial Terms for running Claude Code in a product, and OpenAI's for Codex. The owner decided to release 0.1.0 without that.
