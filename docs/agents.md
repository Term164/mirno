# Agents on this computer

Mirno can answer with an agent a person has installed and signed in to. It starts their unmodified program, gives it Mirno's tools and nothing else, and leaves the sign-in to it. Mirno never reads a token.

Claude Code is the first one. Codex is planned the same way. Programs that Mirno does not start are [paired](programs.md) instead.

## One answer

1. Mirno makes a key for this answer and starts `claude` in an empty folder, with the listed environment variables only and the key among them.
2. Claude Code starts `mirno-mcp`, which connects to a private socket and shows the key. The key opens one connection, and only for the process group of the program it was made for.
3. Claude Code lists its tools. Mirno goes on only when they are exactly Mirno's. Until then no tool call passes. Otherwise it ends the key and stops the program.
4. Each tool call goes to the same tool host every other caller uses, so grants, limits and the SQL check apply. The agent gets text, never the data of a view.
5. When the answer is done, stopped or has failed, the key ends first. Then the program and everything in its process group is stopped, and so are its queries.

What was said before comes from Mirno's encrypted store, up to `limits.agentHistoryMaxChars`. A provider only gets back what it said itself, together with the questions and the SQL behind its answers. Claude Code saves nothing about the session.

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
pnpm test:agents             # a scripted stand-in for Claude Code, part of CI
pnpm test:agents:live        # the real one; uses your sign-in and counts towards your usage
```

## Limits

- Not on Windows yet. A private pipe needs code this project does not allow itself, so the agent is shown as unavailable there.
- Another program of the same user can read the environment of a running program, and the key with it. Mirno asks the system who is calling, so the key is of no use to that program. A program that can take over a process of the same user is outside what Mirno can defend against.
- A setting that an organisation manages on the computer still applies to Claude Code, hooks included. The settings and hooks of the person and of a project do not. This was checked with version 2.1.356 by planting hooks.
- An agent that hangs after it has started is not stopped by a time limit, because it may be waiting for a person. Stop ends it.
- When Mirno crashes, the agent loses its tools at once, but can take a few seconds to finish its sentence.
- Before this ships in an official build, the owner and a lawyer have to read the provider's terms. Anthropic's Commercial Terms apply to running Claude Code in a product.
