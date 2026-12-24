<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/mark-dark.svg">
  <img src="brand/mark.svg" width="72" alt="">
</picture>

# Mirno

**Make production less scary.**

Mirno is an open-source desktop database client for developers and their agents. Ask a question in plain English, follow the answer back to the SQL, and see exactly which rows a proposed change would touch before you decide.

> Mirno means "calmly" in Slovenian. We named it after the feeling we wanted when opening a production database.

## Status

Early development. There are no downloads. It starts with synthetic sample data. You can add SQLite, PostgreSQL and MySQL connections. It can update rows after you reviewed and approved them, and [undo that](docs/changes.md) for seven days, on SQLite, PostgreSQL 18 and MySQL 8.4. On macOS it can ask the Claude Code or Codex you have installed, and other programs can be [paired](docs/programs.md) with it. [What works, and what does not](docs/capabilities.md) has the details for each database, and [`PROGRESS.md`](PROGRESS.md) says how far the work is.

|           | Goal for v0.1                                                             |
| --------- | ------------------------------------------------------------------------- |
| Databases | PostgreSQL, MySQL, SQLite                                                 |
| Agents    | Codex and Claude Code, using your own installation and account. Optional. |
| Platforms | macOS, Windows, Linux                                                     |
| Also      | An MCP server, with results shown inside T3 Code                          |

## Try it from source

You need `rustup`, Node 22 or later and pnpm 11.

```bash
pnpm install
```

```bash
pnpm dev:desktop
```

To use a normal browser against the same service and sample data:

```bash
pnpm dev:web
```

Add `--live-agents` to also ask the Claude Code or Codex you have installed. They then send what you allow to their own service. [How agents work](docs/agents.md).

The [demo](docs/demo.md) is a walk through all of it in about ten minutes.

## How it stays careful

- Every tab keeps the database it was opened on. Switching environment never moves existing work.
- Agents get a read-only connection, one statement at a time, with limits on time, rows and size.
- Agents have no tool to approve a change or to widen their own access.
- Running a query and sending its rows to a model are separate permissions.

The guarantee covers what goes through Mirno. See the [threat model](docs/threat-model.md) for what is enforced today and what is not.

## Documents

| To                                 | Read                                                                                                                                                                                                                                                                                   |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Use it                             | [What works](docs/capabilities.md), [accounts for Mirno](docs/accounts.md), [changing data](docs/changes.md), [backup and recovery](docs/backup.md)                                                                                                                                    |
| Ask with agents and other programs | [Agents](docs/agents.md), [paired programs](docs/programs.md), [views in T3 Code](docs/t3-code.md)                                                                                                                                                                                     |
| Judge its safety                   | [Threat model](docs/threat-model.md), [PostgreSQL and MySQL](docs/server-engines.md), [reporting a problem](SECURITY.md)                                                                                                                                                               |
| Work on it                         | [Contributing](CONTRIBUTING.md), [sample data](docs/fixtures.md), [decisions](docs/decisions.md), [accessibility](docs/accessibility.md), [performance](docs/performance.md), [licences](docs/licenses.md), [setup contract](docs/setup-contract.md), [the brief](docs/spec/README.md) |

## Licence

The source code is under the [MIT licence](LICENSE), and you may build and use it for any purpose, including commercial work.

What Mirno ships that others wrote is named in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt), and [docs/licenses.md](docs/licenses.md) says how that is checked.

When official signed builds exist, the plan is to make them free for personal use and paid for commercial use, with every feature in both. Those terms are not final and nothing is on sale.
